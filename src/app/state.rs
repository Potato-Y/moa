//! Everything moa knows about itself. Nothing here calls a Windows function that could call back
//! into the window procedure, which would find this borrowed. Such calls leave as an [`Effect`].

use super::{ime::Composition, input::Pointer, shells, system::System};
use crate::{
    keys::Action,
    model::{Frame, GridSize, PixelRect, Preedit, Rgb, Theme},
    pty,
    render::{CellMetrics, FontSettings, Gfx, GridPainter, PaintOptions, monospace_families},
    session::{Paste, Session, SessionEvent, SpawnOptions},
    settings::{self, Bell, Settings},
    theme::{self, ThemeStore},
    ui::{
        Banner, BannerAction, BannerKind, DropHint, Page, PointerShape, Response, ShellEntry,
        SizeF, TabInfo, ThemeEntry, Ui, UiAction, UiModel, WindowState,
        strings::{Strings, strings},
        with_page,
    },
    update::{self, Release, Status},
};
use std::{
    collections::VecDeque,
    io,
    path::PathBuf,
    sync::{
        Arc,
        mpsc::{Receiver, channel},
    },
    thread,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{HWND, RECT},
        Graphics::Direct2D::{
            Common::{D2D_RECT_F, D2D1_COLOR_F},
            D2D1_PRIMITIVE_BLEND_COPY, D2D1_PRIMITIVE_BLEND_SOURCE_OVER, ID2D1SolidColorBrush,
        },
        UI::WindowsAndMessaging::{GetClientRect, GetInputState},
    },
    core::Result,
};

/// Output handled before a frame is drawn. With drawing it adds up to one frame at 60 Hz.
const PUMP_BUDGET: Duration = Duration::from_millis(12);
/// How often a flood of output lets input through.
const PUMP_SLICE: Duration = Duration::from_millis(2);
const SAVE_DELAY: Duration = Duration::from_millis(500);
const BLINK_TIME: Duration = Duration::from_secs(10);
const FLASH_TIME: Duration = Duration::from_millis(180);
/// Between tries to get a graphics device back, and between looks at whether moa is still covered.
const PATIENCE: Duration = Duration::from_millis(250);
/// Looking for a new version stays out of the way of the start.
const FIRST_UPDATE: Duration = Duration::from_secs(5);
/// Between looks at whether a day is over.
const NEXT_UPDATE: Duration = Duration::from_secs(60 * 60);
/// The terminal's text size is in points, and one point is a 72nd of an inch.
const BASE_DPI: f32 = 96.0;

/// What only the window can do, in the order it was asked for.
#[derive(Debug)]
pub enum Effect {
    /// The title or the colors of the frame around the window changed.
    Frame,
    Copy(String),
    Paste {
        tab: u64,
    },
    ConfirmPaste {
        tab: u64,
        text: String,
    },
    TerminalMenu,
    /// The top right corner in DIP.
    MainMenu {
        x: f32,
        y: f32,
    },
    ImportThemes,
    OpenThemeSite,
    CopyVersion,
    OpenRepository,
    OpenLicenses,
    PickStartFolder,
    NewWindow,
    FullScreen,
    CloseTab {
        tab: u64,
        ask: bool,
    },
    Beep,
    Attention,
    Update(Release),
}

pub struct Tab {
    pub id: u64,
    pub session: Session,
    options: SpawnOptions,
    pub exit_code: Option<u32>,
}

/// What the interface shows, apart from the interface itself, so that both can be borrowed.
pub struct Scene {
    pub settings: Settings,
    /// Drawn with, so the previewed one while there is one.
    theme: Theme,
    infos: Vec<TabInfo>,
    active: usize,
    themes: Vec<ThemeEntry>,
    fonts: Vec<String>,
    pub shells: Vec<ShellEntry>,
    pub update: Status,
    pub window: WindowState,
    pub system: System,
}

impl Scene {
    pub fn model(&self) -> UiModel<'_> {
        UiModel {
            theme: &self.theme,
            settings: &self.settings,
            tabs: &self.infos,
            active_tab: self.active,
            themes: &self.themes,
            fonts: &self.fonts,
            shells: &self.shells,
            update: &self.update,
            window: self.window,
            korean: self.system.korean,
            reduce_motion: self.system.reduce_motion,
            high_contrast: self.system.high_contrast,
        }
    }

    pub fn strings(&self) -> &'static Strings {
        strings(self.system.korean)
    }
}

struct Graphics {
    gfx: Gfx,
    painter: GridPainter,
    brush: ID2D1SolidColorBrush,
}

type Wake = Arc<dyn Fn() + Send + Sync>;

/// Takes back an import or a reset. On offer while a banner shows its button and the page is still
/// as in `after`, so it never takes back anything else.
struct Undo {
    page: Page,
    before: Settings,
    after: Settings,
}

impl Undo {
    fn result(&self, settings: &Settings) -> Settings {
        with_page(self.page, settings, &self.before)
    }
}

pub struct State {
    pub config_dir: PathBuf,
    pub scene: Scene,
    pub ui: Ui,
    pub tabs: Vec<Tab>,
    pub effects: VecDeque<Effect>,
    pub pointer: Pointer,
    pub composition: Option<Composition>,
    pub scale: f32,
    /// Keys whose press the program got.
    pub sent_keys: Vec<u16>,
    /// The clock that clicks are measured with.
    pub started: Instant,
    /// Half of a character outside the basic plane. Injected text comes in two key presses.
    pub high_surrogate: Option<u16>,

    window: HWND,
    wake: Wake,
    store: ThemeStore,
    fonts: Option<Receiver<Vec<String>>>,
    /// The look for a newer version that runs now.
    pub newer: Option<Receiver<Status>>,
    /// Asks GitHub, except in tests.
    pub look: fn() -> Status,
    undo: Option<Undo>,
    /// The lines every tab keeps. More than in the settings while an undo would need them.
    history: u32,
    next_tab: u64,

    graphics: Option<Graphics>,
    /// Client area in pixels.
    size: (u32, u32),
    cell: CellMetrics,
    grid: GridSize,
    pub origin: (f32, f32),

    redraw: bool,
    more_output: bool,
    /// The latest input or output, which keeps the cursor blinking.
    activity: Instant,
    cursor_on: bool,
    flash: Option<Instant>,
    animate_at: Option<Instant>,
    save_at: Option<Instant>,
    /// `None` when the setup program would not replace this moa anyway.
    pub update_at: Option<Instant>,
    graphics_at: Option<Instant>,
    /// When the last frame reached the display.
    pub presented: Instant,
}

impl State {
    pub fn new(
        window: HWND,
        scale: f32,
        config_dir: PathBuf,
        settings: Settings,
        wake: Wake,
    ) -> Result<Self> {
        let store = ThemeStore::open(&config_dir);
        let theme = store.get(&settings.theme).unwrap_or_else(theme::dark);
        let ui = Ui::new()?;
        let graphics = Graphics::new(window, &settings, scale)?;
        let cell = graphics.painter.metrics();
        let history = settings.scrollback_lines;
        Ok(Self {
            store,
            config_dir,
            scene: Scene {
                theme,
                settings,
                infos: Vec::new(),
                active: 0,
                themes: Vec::new(),
                fonts: Vec::new(),
                shells: shells::installed(),
                update: Status::Unknown,
                window: WindowState {
                    active: false,
                    maximized: false,
                    overhang: 0.0,
                    full_screen: false,
                    caption_buttons: SizeF::default(),
                },
                system: System::read(),
            },
            ui,
            tabs: Vec::new(),
            effects: VecDeque::new(),
            pointer: Pointer::default(),
            composition: None,
            scale,
            sent_keys: Vec::new(),
            started: Instant::now(),
            high_surrogate: None,
            window,
            wake,
            fonts: None,
            newer: None,
            look: update::look,
            undo: None,
            history,
            next_tab: 0,
            graphics: Some(graphics),
            size: client_size(window),
            cell,
            grid: GridSize {
                cols: 1,
                rows: 1,
                cell_width: 1,
                cell_height: 1,
            },
            origin: (0.0, 0.0),
            redraw: true,
            more_output: false,
            activity: Instant::now(),
            cursor_on: true,
            flash: None,
            animate_at: None,
            save_at: None,
            update_at: update::is_installed().then(|| Instant::now() + FIRST_UPDATE),
            graphics_at: None,
            presented: Instant::now(),
        })
    }

    pub fn active_tab(&mut self) -> Option<&mut Tab> {
        self.tabs.get_mut(self.scene.active)
    }

    pub fn tab(&mut self, id: u64) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|tab| tab.id == id)
    }

    pub fn active_id(&self) -> Option<u64> {
        self.tabs.get(self.scene.active).map(|tab| tab.id)
    }

    pub fn is_active(&self, id: u64) -> bool {
        self.index_of(id) == Some(self.scene.active)
    }

    fn index_of(&self, id: u64) -> Option<usize> {
        self.tabs.iter().position(|tab| tab.id == id)
    }

    fn client_dip(&self) -> SizeF {
        SizeF {
            width: self.size.0 as f32 / self.scale,
            height: self.size.1 as f32 / self.scale,
        }
    }

    /// The height of the title bar in pixels.
    pub fn bar_height(&self) -> i32 {
        let area = self.ui.grid_area(self.client_dip(), &self.scene.model());
        ((area.y - self.scene.settings.padding as f32) * self.scale).round() as i32
    }

    pub fn bar_color(&self) -> Rgb {
        Ui::bar_color(&self.scene.model())
    }

    pub fn title(&self) -> &str {
        let info = self.scene.infos.get(self.scene.active);
        info.map_or("moa", |info| &info.title)
    }

    pub fn redraw(&mut self) {
        self.redraw = true;
    }

    /// Something happened that people watch, so the cursor starts a new blink.
    pub fn touch(&mut self) {
        self.activity = Instant::now();
        self.redraw = true;
    }

    pub fn notice(&mut self, text: String) {
        self.ui.show_banner(Banner {
            text,
            buttons: Vec::new(),
            kind: BannerKind::Info,
        });
        self.redraw = true;
    }

    pub fn problem(&mut self, text: String) {
        self.ui.show_banner(Banner {
            text,
            buttons: Vec::new(),
            kind: BannerKind::Problem,
        });
        self.redraw = true;
    }

    fn offer_update(&mut self, release: &Release) {
        let strings = self.scene.strings();
        let text = strings.update_ready;
        let text = text.replace("{}", &release.version().to_string());
        self.ui.show_banner(Banner {
            text,
            buttons: vec![
                (strings.later.into(), BannerAction::Dismiss),
                (strings.open_download.into(), BannerAction::Update),
            ],
            kind: BannerKind::Question,
        });
        self.redraw = true;
    }

    pub fn clipboard_problem(&mut self) {
        self.problem(self.scene.strings().clipboard_failed.into());
    }
}

/// Text from the input method.
impl State {
    /// Finished text goes to the session it was typed into.
    pub fn commit(&mut self, text: &str) {
        self.finish_motion();
        let Some(id) = self.composing_tab() else {
            return;
        };
        let Some(index) = self.index_of(id) else {
            // Its tab is gone.
            self.composition = None;
            return;
        };
        let tab = &mut self.tabs[index];
        let cursor = tab.session.last_frame().cursor;
        tab.session.clear_selection();
        if tab.exit_code.is_none() {
            tab.session.commit_text(text);
            self.composition
                .get_or_insert_with(|| Composition::new(id, cursor))
                .finish(text, Instant::now());
        }
        self.touch();
    }

    /// Finishes the open composition without help from the input method.
    pub fn commit_open(&mut self) {
        let text = self
            .composition
            .as_ref()
            .map(|it| it.composing().to_owned());
        if let Some(text) = text {
            self.commit(&text);
        }
    }

    pub fn compose(&mut self, preedit: Preedit) {
        self.redraw = true;
        if preedit.text.is_empty() && self.composition.is_none() {
            return;
        }
        let Some(id) = self.composing_tab() else {
            return;
        };
        let Some(tab) = self.tab(id) else { return };
        let cursor = tab.session.last_frame().cursor;
        if !cursor.in_view {
            tab.session.scroll_to_bottom();
        }
        let composition = self.composition.take();
        let mut composition = composition
            .filter(|composition| composition.tab == id)
            .unwrap_or_else(|| Composition::new(id, cursor));
        composition.compose(preedit);
        self.composition = Some(composition);
    }

    fn composing_tab(&self) -> Option<u64> {
        let open = self.composition.as_ref().filter(|it| it.is_open());
        open.map(|it| it.tab).or_else(|| self.active_id())
    }
}

/// Tabs.
impl State {
    /// Starts the shell from the settings unless `command` names another one.
    pub fn open_tab(&mut self, command: Option<String>, dir: Option<PathBuf>) -> io::Result<()> {
        let settings = &self.scene.settings;
        let home = || std::env::var_os("USERPROFILE").map(PathBuf::from);
        let options = SpawnOptions {
            command: command.or_else(|| settings.shell.clone()),
            cwd: dir.or_else(|| settings.start_dir.clone()).or_else(home),
            env: Vec::new(),
            scrollback_lines: settings.scrollback_lines,
        };
        let session = self.spawn(options)?;
        let index = self.tabs.len();
        self.tabs.push(session);
        self.scene.infos.push(TabInfo {
            title: String::new(),
            attention: false,
        });
        self.name_tab(index);
        self.layout();
        self.show_tab(index);
        Ok(())
    }

    /// Falls back to the default shell, and says so.
    fn spawn(&mut self, mut options: SpawnOptions) -> io::Result<Tab> {
        let start = |state: &Self, options: &SpawnOptions| {
            let wake = state.wake.clone();
            Session::spawn(options, state.grid, &state.scene.theme, move || wake())
        };
        let mut session = start(self, &options);
        if session.is_err()
            && let Some(command) = options.command.take()
        {
            session = start(self, &options);
            self.problem(self.scene.strings().shell_failed.replace("{}", &command));
        }
        let mut session = session?;
        let settings = &self.scene.settings;
        session.set_cursor(settings.cursor, settings.cursor_blink);
        session.set_scrollback(self.history);
        self.next_tab += 1;
        Ok(Tab {
            id: self.next_tab,
            session,
            options,
            exit_code: None,
        })
    }

    pub fn restart_tab(&mut self) {
        let index = self.scene.active;
        // Never ends a program that still runs.
        let gone = self.tabs.get(index).filter(|tab| tab.exit_code.is_some());
        let Some(options) = gone.map(|tab| tab.options.clone()) else {
            return;
        };
        match self.spawn(options) {
            Ok(tab) => {
                self.let_go();
                self.tabs[index] = tab;
                self.name_tab(index);
                self.show_tab(index);
            }
            Err(error) => self.problem(error.to_string()),
        }
    }

    pub fn remove_tab(&mut self, id: u64) {
        let Some(index) = self.index_of(id) else {
            return;
        };
        if index == self.scene.active {
            self.let_go();
        }
        self.tabs.remove(index);
        self.scene.infos.remove(index);
        self.ui.tab_closed(index);
        let active = self.scene.active;
        if index == active {
            self.show_tab(index.min(self.tabs.len().saturating_sub(1)));
        } else if index < active {
            self.scene.active -= 1;
        }
        self.redraw = true;
    }

    /// Ends every program and waits until they are gone.
    pub fn end(&mut self) {
        let closing: Vec<_> = self.tabs.drain(..).map(|tab| tab.session.close()).collect();
        for thread in closing.into_iter().flatten() {
            let _ = thread.join();
        }
        self.scene.infos.clear();
        self.scene.active = 0;
    }

    pub fn select_tab(&mut self, index: usize) {
        if index != self.scene.active && index < self.tabs.len() {
            self.let_go();
            self.focus(false);
            self.show_tab(index);
        }
    }

    fn show_tab(&mut self, index: usize) {
        self.scene.active = index;
        if let Some(info) = self.scene.infos.get_mut(index) {
            info.attention = false;
        }
        if self.scene.window.active {
            self.focus(true);
        }
        if let Some(graphics) = &mut self.graphics {
            graphics.painter.invalidate();
        }
        // It was about the program shown until now.
        self.ui.withdraw_banner(BannerAction::RestartShell);
        self.tell_exit();
        self.touch();
        self.effects.push_back(Effect::Frame);
    }

    /// Tells the program, but only if it is the one on screen.
    pub fn focus(&mut self, focused: bool) {
        if let Some(tab) = self.active_tab() {
            tab.session.focus(focused);
        }
    }

    /// Offers a restart while the shown program is gone.
    fn tell_exit(&mut self) {
        if let Some(code) = self.active_tab().and_then(|tab| tab.exit_code) {
            let strings = self.scene.strings();
            self.ui.show_banner(Banner {
                text: strings.exited.replace("{}", &code.to_string()),
                buttons: vec![(strings.restart.into(), BannerAction::RestartShell)],
                kind: BannerKind::Problem,
            });
        }
    }

    fn name_tab(&mut self, index: usize) {
        let tab = &self.tabs[index];
        let title = tab.session.title().trim();
        // The console names a new window after the file it runs, which says less than the name of
        // the shell.
        let is_file = title.to_ascii_lowercase().ends_with(".exe") && title.contains('\\');
        self.scene.infos[index].title = if title.is_empty() || is_file {
            shell_label(tab.options.command.as_deref(), &self.scene.shells)
        } else {
            title.into()
        };
    }
}

fn shell_label(command: Option<&str>, shells: &[ShellEntry]) -> String {
    let Some(command) = command else {
        // The engine picks the same way: PowerShell 7 if it is there.
        return shells
            .first()
            .map_or("moa".into(), |shell| shell.label.clone());
    };
    if let Some(shell) = shells.iter().find(|shell| shell.command == command) {
        return shell.label.clone();
    }
    let program = match command.strip_prefix('"') {
        Some(rest) => rest.split('"').next(),
        None => command.split_whitespace().next(),
    };
    let program = PathBuf::from(program.unwrap_or_default());
    program
        .file_stem()
        .map_or("moa".into(), |stem| stem.to_string_lossy().into_owned())
}

/// Settings and themes.
impl State {
    pub fn change(&mut self, new: Settings) {
        let old = std::mem::replace(&mut self.scene.settings, new);
        let new = &self.scene.settings;
        if old.theme != new.theme {
            let theme = self.store.get(&new.theme).unwrap_or_else(theme::dark);
            self.draw_with(theme);
        }
        self.follow_undo();
        let new = &self.scene.settings;
        if (old.cursor, old.cursor_blink) != (new.cursor, new.cursor_blink) {
            for tab in &mut self.tabs {
                tab.session.set_cursor(new.cursor, new.cursor_blink);
            }
        }
        if font(&old) != font(new) {
            self.renew_painter();
        } else if old.padding != new.padding {
            self.layout();
        }
        self.save_at = Some(Instant::now() + SAVE_DELAY);
        self.redraw = true;
    }

    fn undo_is_over(&self) -> bool {
        let settings = &self.scene.settings;
        self.undo.as_ref().is_some_and(|undo| {
            !self.ui.offers(BannerAction::Undo)
                || with_page(undo.page, settings, &undo.after) != *settings
        })
    }

    /// Drops an undo that is over, and gives every tab the history it needs now.
    fn follow_undo(&mut self) {
        if self.undo_is_over() {
            self.undo = None;
            self.ui.withdraw_banner(BannerAction::Undo);
        }
        let settings = &self.scene.settings;
        let undone = self.undo.as_ref().map(|undo| undo.result(settings));
        let history = undone.map_or(0, |undone| undone.scrollback_lines);
        let history = history.max(settings.scrollback_lines);
        if self.history != history {
            self.history = history;
            for tab in &mut self.tabs {
                tab.session.set_scrollback(history);
            }
        }
    }

    fn draw_with(&mut self, theme: Theme) {
        for tab in &mut self.tabs {
            tab.session.set_theme(&theme);
        }
        self.scene.theme = theme;
        self.redraw = true;
        self.effects.push_back(Effect::Frame);
    }

    pub fn open_about(&mut self) {
        self.prepare_panel();
        let response = self.ui.open_about();
        self.respond(response);
    }

    /// The panel shows the themes on disk and the fonts of this machine.
    fn prepare_panel(&mut self) {
        self.list_themes();
        if self.fonts.is_none() {
            // Opens every font there is, which takes a moment.
            let (sender, receiver) = channel();
            let wake = self.wake.clone();
            thread::spawn(move || {
                let _ = sender.send(monospace_families());
                wake();
            });
            self.fonts = Some(receiver);
        }
    }

    /// Once a day, for the notice.
    fn look_for_update(&mut self) {
        // A look that people asked for has no notice, so the one of today is still to come.
        if self.newer.is_none()
            && self.scene.settings.check_updates
            && update::is_due(&self.config_dir)
        {
            self.start_look();
        }
    }

    /// People wait for the answer in the panel. A look that runs already answers them too.
    fn ask_for_update(&mut self) {
        self.scene.update = Status::Looking;
        self.redraw = true;
        if self.newer.is_none() {
            self.start_look();
        }
    }

    fn start_look(&mut self) {
        let (sender, receiver) = channel();
        let wake = self.wake.clone();
        let look = self.look;
        thread::spawn(move || {
            let _ = sender.send(look());
            wake();
        });
        self.newer = Some(receiver);
    }

    fn end_look(&mut self, found: Status) {
        self.newer = None;
        let asked = self.scene.update == Status::Looking;
        match &found {
            Status::Newer(release) if !asked => self.offer_update(release),
            // Nobody waits for it, and what is known stays true.
            Status::Failed if !asked => return,
            // The version of an older notice was taken back.
            Status::Latest => self.ui.withdraw_banner(BannerAction::Update),
            _ => {}
        }
        self.scene.update = found;
        self.redraw = true;
    }

    fn list_themes(&mut self) {
        let entry = |theme: Theme| ThemeEntry {
            imported: ![theme::DARK, theme::LIGHT].contains(&theme.name.as_str()),
            theme,
        };
        self.scene.themes = self.store.list().into_iter().map(entry).collect();
        self.redraw = true;
    }

    pub fn import_themes(&mut self, files: &[PathBuf]) {
        let strings = self.scene.strings();
        let mut problems = Vec::new();
        let mut imported = None;
        for file in files {
            match self.store.import(file) {
                Ok(theme) => imported = Some(theme.name),
                Err(error) => {
                    let name = file.file_name().unwrap_or_default().to_string_lossy();
                    let reason = error.message(self.scene.system.korean);
                    problems.push(format!("{name}: {reason}"));
                }
            }
        }
        self.list_themes();
        if let Some(name) = imported {
            let old = self.scene.settings.clone();
            // An imported file can replace the theme in use, whose name then stays the same.
            if let Some(theme) = self.store.get(&name) {
                self.draw_with(theme);
            }
            let undo = (old.theme != name).then(|| (strings.undo.into(), BannerAction::Undo));
            self.ui.show_banner(Banner {
                text: strings.theme_applied.replace("{}", &name),
                buttons: undo.into_iter().collect(),
                kind: BannerKind::Info,
            });
            let new = Settings {
                theme: name,
                ..old.clone()
            };
            self.undo = Some(Undo {
                page: Page::Theme,
                before: old,
                after: new.clone(),
            });
            self.change(new);
        }
        if !problems.is_empty() {
            self.problem(problems.join(" "));
        }
    }

    fn remove_theme(&mut self, name: &str) {
        if let Err(error) = self.store.remove(name) {
            let text = self.scene.strings().remove_failed;
            self.problem(text.replace("{}", &error.to_string()));
        } else if self.scene.settings.theme == name {
            self.change(Settings {
                theme: theme::DARK.into(),
                ..self.scene.settings.clone()
            });
        }
        self.list_themes();
    }

    fn reset(&mut self, page: Page) {
        let strings = self.scene.strings();
        let old = self.scene.settings.clone();
        let new = with_page(page, &old, &Settings::default());
        self.undo = Some(Undo {
            page,
            before: old,
            after: new.clone(),
        });
        self.ui.show_banner(Banner {
            text: strings.page_reset.replace("{}", page.label(strings)),
            buttons: vec![(strings.undo.into(), BannerAction::Undo)],
            kind: BannerKind::Info,
        });
        self.change(new);
    }

    fn preview(&mut self, name: &str) {
        let entry = self
            .scene
            .themes
            .iter()
            .find(|entry| entry.theme.name == name);
        if let Some(theme) = entry.map(|entry| entry.theme.clone()) {
            self.draw_with(theme);
        }
    }

    fn end_preview(&mut self) {
        let name = &self.scene.settings.theme;
        if self.scene.theme.name != *name {
            self.draw_with(self.store.get(name).unwrap_or_else(theme::dark));
        }
    }

    /// Writes changes that are still waiting.
    pub fn save(&mut self) {
        if self.save_at.take().is_some()
            && let Err(error) = self.scene.settings.save(&self.config_dir)
        {
            let text = self.scene.strings().save_failed;
            self.problem(text.replace("{}", &error.to_string()));
        }
    }

    pub fn read_system(&mut self) {
        self.scene.system = System::read();
        if let Some(graphics) = &mut self.graphics {
            // Font smoothing may be what changed.
            graphics.painter.invalidate();
        }
        self.redraw = true;
        self.effects.push_back(Effect::Frame);
    }
}

fn font(settings: &Settings) -> FontSettings {
    FontSettings {
        family: settings.font_family.clone(),
        size_pt: settings.font_size,
        line_height: settings.line_height,
    }
}

/// What people ask for.
impl State {
    pub fn respond(&mut self, response: Response) -> Option<PointerShape> {
        self.redraw |= response.redraw;
        for action in response.actions {
            self.carry_out(action);
        }
        response.cursor
    }

    fn carry_out(&mut self, action: UiAction) {
        match action {
            UiAction::Run(action) => {
                self.act(action);
            }
            UiAction::SelectTab(index) => self.select_tab(index),
            UiAction::CloseTab(index) => self.ask_to_close(index),
            UiAction::ShowMenu { x, y } => self.effects.push_back(Effect::MainMenu { x, y }),
            UiAction::Change(settings) => self.change(settings),
            UiAction::PreviewTheme(name) => self.preview(&name),
            UiAction::EndPreview => self.end_preview(),
            UiAction::ImportThemes => self.effects.push_back(Effect::ImportThemes),
            UiAction::RemoveTheme(name) => self.remove_theme(&name),
            UiAction::ResetPage(page) => self.reset(page),
            UiAction::OpenThemeSite => self.effects.push_back(Effect::OpenThemeSite),
            UiAction::LookForUpdate => self.ask_for_update(),
            UiAction::CopyVersion => self.effects.push_back(Effect::CopyVersion),
            UiAction::OpenRepository => self.effects.push_back(Effect::OpenRepository),
            UiAction::OpenLicenses => self.effects.push_back(Effect::OpenLicenses),
            UiAction::PickStartFolder => self.effects.push_back(Effect::PickStartFolder),
            UiAction::ScrollTo(offset) => {
                if let Some(tab) = self.active_tab() {
                    tab.session.scroll_to_offset(offset);
                }
                self.redraw = true;
            }
            UiAction::Banner(BannerAction::RestartShell) => self.restart_tab(),
            UiAction::OpenDownload | UiAction::Banner(BannerAction::Update) => {
                if let Status::Newer(release) = &self.scene.update {
                    self.effects.push_back(Effect::Update(release.clone()));
                }
            }
            UiAction::Banner(BannerAction::Dismiss) => {}
            UiAction::Banner(BannerAction::Undo) => {
                if let Some(undo) = self.undo.take() {
                    self.change(undo.result(&self.scene.settings));
                }
            }
        }
    }

    fn ask_to_close(&mut self, index: usize) {
        if let Some(tab) = self.tabs.get(index) {
            let close = Effect::CloseTab {
                tab: tab.id,
                ask: true,
            };
            self.effects.push_back(close);
        }
    }

    /// False when the key should go to the program instead.
    pub fn act(&mut self, action: Action) -> bool {
        self.redraw = true;
        let active = self.scene.active;
        let count = self.tabs.len().max(1);
        match action {
            Action::NewTab => self.new_tab(None),
            Action::NewWindow => self.effects.push_back(Effect::NewWindow),
            Action::CloseTab => self.ask_to_close(active),
            Action::NextTab => self.select_tab((active + 1) % count),
            Action::PreviousTab => self.select_tab((active + count - 1) % count),
            Action::Copy => {
                self.copy_selection();
            }
            Action::CopyOrInterrupt => return self.copy_selection(),
            Action::Paste => self.paste_clipboard(),
            Action::PasteText => {
                if !super::clipboard::has_text() {
                    return false;
                }
                self.paste_clipboard();
            }
            Action::SelectAll => {
                if let Some(tab) = self.active_tab() {
                    tab.session.select_all();
                }
            }
            Action::FontLarger => self.resize_font(Some(1.0)),
            Action::FontSmaller => self.resize_font(Some(-1.0)),
            Action::FontReset => self.resize_font(None),
            Action::SwitchFocus => return self.ui.switch_keys(),
            Action::Settings if self.ui.settings_open() && !self.ui.panel_has_keys() => {
                self.ui.switch_keys();
            }
            Action::Settings => {
                self.prepare_panel();
                let page = self.ui.last_page();
                let response = self.ui.open_panel(page);
                self.respond(response);
            }
            Action::FullScreen => self.effects.push_back(Effect::FullScreen),
            Action::ScrollPageUp => self.scroll(-(self.grid.rows as isize)),
            Action::ScrollPageDown => self.scroll(self.grid.rows as isize),
            Action::ScrollTop => self.carry_out(UiAction::ScrollTo(0)),
            Action::ScrollBottom => {
                if let Some(tab) = self.active_tab() {
                    tab.session.scroll_to_bottom();
                }
            }
        }
        true
    }

    pub fn new_tab(&mut self, command: Option<String>) {
        self.let_go();
        self.focus(false);
        if let Err(error) = self.open_tab(command, None) {
            self.focus(true);
            self.problem(error.to_string());
        }
    }

    pub fn scroll(&mut self, lines: isize) {
        if let Some(tab) = self.active_tab() {
            tab.session.scroll_lines(lines);
        }
        self.redraw = true;
    }

    fn resize_font(&mut self, by: Option<f32>) {
        let range = settings::FONT_SIZE;
        let size = match by {
            Some(by) => self.scene.settings.font_size + by,
            None => Settings::default().font_size,
        };
        self.change(Settings {
            font_size: size.clamp(*range.start(), *range.end()),
            ..self.scene.settings.clone()
        });
    }

    pub fn copy_selection(&mut self) -> bool {
        let text = self.active_tab().and_then(|tab| {
            let text = tab.session.selection_text()?;
            tab.session.clear_selection();
            Some(text)
        });
        let any = text.is_some();
        self.effects.extend(text.map(Effect::Copy));
        any
    }

    pub fn paste_clipboard(&mut self) {
        let tab = self.active_id();
        self.effects.extend(tab.map(|tab| Effect::Paste { tab }));
    }

    pub fn paste(&mut self, id: u64, text: String, confirmed: bool) {
        self.finish_motion();
        let allowed = confirmed || !self.scene.settings.confirm_multiline_paste;
        let Some(tab) = self.tab(id) else {
            return;
        };
        tab.session.clear_selection();
        if tab.session.paste(&text, allowed) == Paste::NeedsConfirmation {
            self.effects
                .push_back(Effect::ConfirmPaste { tab: id, text });
        }
        self.touch();
    }

    pub fn set_drop_hint(&mut self, hint: Option<DropHint>) {
        self.ui.set_drop_hint(hint);
        self.redraw = true;
    }

    pub fn warn_about_console(&mut self) {
        if !pty::uses_bundled_console() {
            self.problem(self.scene.strings().console_missing.into());
        }
    }
}

/// Output, time, and drawing.
impl State {
    /// Works through program output, but only as long as nobody types.
    pub fn pump(&mut self) {
        let started = Instant::now();
        self.more_output = false;
        let active = self.scene.active;
        let order = (active..self.tabs.len()).chain(0..active);
        for index in order {
            loop {
                let pump = self.tabs[index].session.pump(PUMP_SLICE);
                if pump.changed && index == active {
                    self.touch();
                }
                if !pump.more {
                    break;
                }
                // Other tabs get one slice each, so none of them stops for good.
                if index != active
                    || started.elapsed() >= PUMP_BUDGET
                    || unsafe { GetInputState() }.as_bool()
                {
                    self.more_output = true;
                    break;
                }
            }
            for event in self.tabs[index].session.take_events() {
                self.on_event(index, event);
            }
        }
        if let Some(fonts) = self.fonts.as_ref().and_then(|fonts| fonts.try_recv().ok()) {
            self.scene.fonts = fonts;
            self.redraw = true;
        }
        let found = self.newer.as_ref().and_then(|newer| newer.try_recv().ok());
        if let Some(found) = found {
            self.end_look(found);
        }
    }

    fn on_event(&mut self, index: usize, event: SessionEvent) {
        let shown = index == self.scene.active;
        match event {
            SessionEvent::TitleChanged => {
                self.name_tab(index);
                self.redraw = true;
                if shown {
                    self.effects.push_back(Effect::Frame);
                }
            }
            SessionEvent::Bell => match self.scene.settings.bell {
                Bell::Off => {}
                Bell::Sound => self.effects.push_back(Effect::Beep),
                Bell::Visual => {
                    if shown {
                        self.flash = Some(Instant::now());
                    }
                    self.want_attention(index);
                }
            },
            SessionEvent::SetClipboard(text) => self.effects.push_back(Effect::Copy(text)),
            SessionEvent::Exited(0) => {
                let tab = self.tabs[index].id;
                self.effects.push_back(Effect::CloseTab { tab, ask: false });
            }
            SessionEvent::Exited(code) => {
                self.tabs[index].exit_code = Some(code);
                if shown {
                    self.tell_exit();
                }
                self.want_attention(index);
            }
        }
    }

    fn want_attention(&mut self, index: usize) {
        self.scene.infos[index].attention = index != self.scene.active;
        self.redraw = true;
        if !self.scene.window.active {
            self.effects.push_back(Effect::Attention);
        }
    }

    /// Does what is due by now.
    pub fn follow_clock(&mut self) {
        let now = Instant::now();
        let due = |at: Option<Instant>| at.is_some_and(|at| at <= now);
        if due(self.save_at) {
            self.save();
        }
        if due(self.update_at) {
            self.update_at = Some(now + NEXT_UPDATE);
            self.look_for_update();
        }
        self.follow_undo();
        self.drag_on(now);
        self.report_motion(now);
        let composition = self.composition.as_ref().and_then(Composition::wake_at);
        self.redraw |= due(self.animate_at)
            || due(self.ui.wake_at())
            || due(composition)
            || self.flash.is_some()
            || self.blink(now).0 != self.cursor_on;
    }

    /// Whether the cursor shows, and when that changes.
    fn blink(&self, now: Instant) -> (bool, Option<Instant>) {
        let steady = (true, None);
        let Some(period) = self.scene.system.blink else {
            return steady;
        };
        let cursor = self
            .tabs
            .get(self.scene.active)
            .map(|tab| tab.session.last_frame().cursor);
        let blinks =
            cursor.is_some_and(|cursor| cursor.visible && cursor.in_view && cursor.blinking);
        let idle = now.saturating_duration_since(self.activity);
        if !blinks || !self.scene.window.active || idle >= BLINK_TIME || self.composition.is_some()
        {
            return steady;
        }
        let half = (idle.as_nanos() / period.as_nanos()) as u32;
        (half % 2 == 0, Some(self.activity + period * (half + 1)))
    }

    /// How long nothing has to happen without a message or output. `None` is for good.
    pub fn sleep(&self, visible: bool) -> Option<Duration> {
        let now = Instant::now();
        let drawing = [
            (self.redraw && self.graphics.is_some()).then_some(now),
            self.graphics_at,
            self.animate_at,
            self.ui.wake_at(),
            self.composition.as_ref().and_then(Composition::wake_at),
            self.blink(now).1,
        ];
        let hidden = [self.redraw.then(|| now + PATIENCE)];
        let drawing: &[_] = if visible { &drawing } else { &hidden };
        let always = [
            (self.more_output || self.undo_is_over()).then_some(now),
            self.save_at,
            self.update_at,
            self.pointer.drag_at,
            self.pointer.motion_at,
        ];
        let next = drawing.iter().chain(&always).flatten().min()?;
        Some(next.saturating_duration_since(now))
    }

    pub fn wants_drawing(&self) -> bool {
        self.redraw && self.size.0 > 0 && self.size.1 > 0
    }

    pub fn resize(&mut self, size: (u32, u32)) {
        if size == self.size {
            return;
        }
        self.size = size;
        if let Some(graphics) = &mut self.graphics
            && graphics.gfx.resize(size.0, size.1).is_err()
        {
            self.lose_graphics();
        }
        self.layout();
    }

    pub fn rescale(&mut self, scale: f32) {
        self.scale = scale;
        self.renew_painter();
    }

    fn renew_painter(&mut self) {
        if let Some(graphics) = &mut self.graphics {
            let font = font(&self.scene.settings);
            match GridPainter::new(&graphics.gfx, &font, self.scale * BASE_DPI) {
                Ok(painter) => {
                    self.cell = painter.metrics();
                    graphics.painter = painter;
                }
                Err(_) => self.lose_graphics(),
            }
        }
        self.layout();
    }

    /// Fits the terminals into the window.
    pub fn layout(&mut self) {
        let area = self.ui.grid_area(self.client_dip(), &self.scene.model());
        let pixels = |dip: f32| (dip * self.scale).round();
        self.origin = (pixels(area.x), pixels(area.y));
        let cells = |dip: f32, cell: u32| (pixels(dip) as u32 / cell).clamp(1, 1000) as u16;
        self.grid = GridSize {
            cols: cells(area.width, self.cell.width),
            rows: cells(area.height, self.cell.height),
            cell_width: self.cell.width,
            cell_height: self.cell.height,
        };
        for tab in &mut self.tabs {
            tab.session.resize(self.grid);
        }
        self.redraw = true;
    }

    pub fn cell_size(&self) -> (u32, u32) {
        (self.cell.width, self.cell.height)
    }

    /// Everything that belongs to the lost device goes, and `draw` makes it again.
    pub fn lose_graphics(&mut self) {
        self.graphics = None;
        self.graphics_at = Some(Instant::now());
        self.redraw = true;
    }

    /// Draws one frame, and waits until the display takes it.
    pub fn draw(&mut self) {
        if self.graphics.is_none() {
            if self.graphics_at.is_some_and(|at| at > Instant::now()) {
                return;
            }
            match Graphics::new(self.window, &self.scene.settings, self.scale) {
                Ok(graphics) => {
                    self.cell = graphics.painter.metrics();
                    self.graphics = Some(graphics);
                    self.graphics_at = None;
                    self.layout();
                }
                Err(_) => {
                    self.graphics_at = Some(Instant::now() + PATIENCE);
                    return;
                }
            }
        }
        self.redraw = false;
        match self.paint() {
            Ok(moving) => {
                self.redraw |= moving;
                self.presented = Instant::now();
            }
            Err(_) => {
                self.lose_graphics();
                // A device that fails at once would otherwise keep the processor busy.
                self.graphics_at = Some(Instant::now() + PATIENCE);
            }
        }
    }

    fn paint(&mut self) -> Result<bool> {
        let now = Instant::now();
        self.cursor_on = self.blink(now).0;
        let size = self.client_dip();
        let (Some(graphics), Some(tab)) =
            (&mut self.graphics, self.tabs.get_mut(self.scene.active))
        else {
            return Ok(false);
        };
        let Graphics {
            gfx,
            painter,
            brush,
        } = graphics;
        let model = self.scene.model();

        self.animate_at = tab.session.animate().map(|wait| now + wait);
        tab.session.frame();
        let session = &tab.session;
        let mut frame = session.last_frame();
        let anchored;
        let mut preedit = None;
        if let Some(composition) = &mut self.composition
            && composition.tab == tab.id
        {
            let cursor = composition.place(frame.cursor, now);
            preedit = composition.preedit();
            if preedit.is_some() && cursor != frame.cursor {
                anchored = Frame {
                    cursor,
                    ..frame.clone()
                };
                frame = &anchored;
            }
        }
        if self
            .composition
            .as_ref()
            .is_some_and(|it| it.preedit().is_none())
        {
            self.composition = None;
        }
        self.ui.set_scroll(session.scrollbar());

        let options = PaintOptions {
            theme: model.theme,
            focused: model.window.active && !self.ui.panel_has_keys(),
            cursor_on: self.cursor_on,
            cursor_shape_override: None,
            preedit: preedit.as_ref(),
            background_opacity: model.settings.opacity,
        };
        let top = (self.origin.1 - model.settings.padding as f32 * self.scale).round();
        let content = D2D_RECT_F {
            left: 0.0,
            top,
            right: self.size.0 as f32,
            bottom: self.size.1 as f32,
        };
        let dc = gfx.begin();
        unsafe {
            brush.SetColor(&color(frame.background, options.background_opacity));
            dc.SetPrimitiveBlend(D2D1_PRIMITIVE_BLEND_COPY);
            dc.FillRectangle(&content, &*brush);
            dc.SetPrimitiveBlend(D2D1_PRIMITIVE_BLEND_SOURCE_OVER);
        }
        painter.paint(dc, self.origin, frame, &options, &mut |key| {
            session.image(key)
        })?;

        let flashed = self
            .flash
            .map(|since| now.duration_since(since).as_secs_f32());
        let left = flashed.map_or(0.0, |time| 1.0 - time / FLASH_TIME.as_secs_f32());
        if left > 0.0 {
            let strength = if model.reduce_motion { 0.5 } else { left };
            unsafe {
                brush.SetColor(&color(frame.foreground, 0.16 * strength));
                dc.FillRectangle(&content, &*brush);
            }
        } else {
            self.flash = None;
        }

        let dpi = self.scale * BASE_DPI;
        unsafe { dc.SetDpi(dpi, dpi) };
        let moving = self.ui.paint(dc, size, &model, now);
        unsafe { dc.SetDpi(BASE_DPI, BASE_DPI) };
        let moving = moving?;
        gfx.present()?;
        Ok(moving || self.flash.is_some())
    }

    /// Where the composition is, in pixels of the client area.
    pub fn composition_area(&mut self) -> Option<PixelRect> {
        let now = Instant::now();
        let (graphics, tab) = (self.graphics.as_ref()?, self.tabs.get(self.scene.active)?);
        let mut frame = tab.session.last_frame().clone();
        let mut preedit = Default::default();
        if let Some(composition) = &mut self.composition {
            frame.cursor = composition.place(frame.cursor, now);
            preedit = composition.preedit().unwrap_or_default();
        }
        let area = graphics.painter.preedit_rect(&frame, &preedit)?;
        Some(PixelRect {
            x: area.x + self.origin.0 as u32,
            y: area.y + self.origin.1 as u32,
            ..area
        })
    }
}

impl Graphics {
    fn new(window: HWND, settings: &Settings, scale: f32) -> Result<Self> {
        let gfx = Gfx::for_window(window)?;
        let painter = GridPainter::new(&gfx, &font(settings), scale * BASE_DPI)?;
        // Nothing is drawn yet, so the empty frame that `begin` starts only lends its context.
        let brush = unsafe {
            gfx.begin()
                .CreateSolidColorBrush(&D2D1_COLOR_F::default(), None)?
        };
        gfx.present()?;
        Ok(Self {
            gfx,
            painter,
            brush,
        })
    }
}

fn client_size(window: HWND) -> (u32, u32) {
    let mut client = RECT::default();
    // Fails only for a window that is gone.
    let _ = unsafe { GetClientRect(window, &mut client) };
    (client.right as u32, client.bottom as u32)
}

fn color(rgb: Rgb, alpha: f32) -> D2D1_COLOR_F {
    let channel = |value: u8| f32::from(value) / 255.0;
    D2D1_COLOR_F {
        r: channel(rgb.r),
        g: channel(rgb.g),
        b: channel(rgb.b),
        a: alpha,
    }
}
