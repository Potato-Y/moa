use super::colors::{Colors, READABLE};
use super::*;
use crate::keys::{ACTIONS, Chord};
use crate::model::{CursorShape, ImagePixels};
use crate::render::Gfx;
use crate::settings::{Bell, RightClick};
use crate::theme;
use crate::update::Release;
use std::path::PathBuf;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

mod about;
mod search;

const SIZE: SizeF = SizeF {
    width: 960.0,
    height: 640.0,
};
const SIZES: [(f32, f32); 8] = [
    (320.0, 200.0),
    (320.0, 640.0),
    (480.0, 320.0),
    (559.0, 400.0),
    (560.0, 400.0),
    (960.0, 640.0),
    (1280.0, 720.0),
    (2560.0, 1440.0),
];
const PAGES: [Page; 4] = [Page::Theme, Page::Look, Page::Terminal, Page::Shortcuts];

/// Stands in for the app: keeps the state and does what the interface asks for.
struct App {
    ui: Ui,
    state: State,
    /// Everything asked for so far.
    actions: Vec<UiAction>,
}

struct State {
    settings: Settings,
    preview: Option<String>,
    themes: Vec<ThemeEntry>,
    fonts: Vec<String>,
    shells: Vec<ShellEntry>,
    update: Status,
    tabs: Vec<TabInfo>,
    active: usize,
    window: WindowState,
    korean: bool,
    reduce_motion: bool,
}

impl State {
    fn model(&self) -> UiModel<'_> {
        let name = self.preview.as_ref().unwrap_or(&self.settings.theme);
        let entry = self.themes.iter().find(|entry| entry.theme.name == *name);
        UiModel {
            theme: &entry.expect("a known theme").theme,
            settings: &self.settings,
            tabs: &self.tabs,
            active_tab: self.active,
            themes: &self.themes,
            fonts: &self.fonts,
            shells: &self.shells,
            update: &self.update,
            window: self.window,
            korean: self.korean,
            reduce_motion: self.reduce_motion,
            high_contrast: false,
        }
    }
}

impl App {
    fn new() -> Self {
        let mut themes: Vec<ThemeEntry> = [theme::dark(), theme::light()]
            .map(|theme| ThemeEntry {
                theme,
                imported: false,
            })
            .into();
        themes.extend((1..=12).map(|number| ThemeEntry {
            theme: Theme {
                name: format!("Imported {number}"),
                ..theme::dark()
            },
            imported: true,
        }));
        let mut ui = Ui::new().unwrap();
        ui.size = SIZE;
        let mut app = Self {
            ui,
            state: State {
                settings: Settings::default(),
                preview: None,
                themes,
                fonts: vec!["Consolas".into(), "Courier New".into()],
                shells: ["pwsh.exe", "cmd.exe"]
                    .map(|command| ShellEntry {
                        label: command.into(),
                        command: command.into(),
                    })
                    .into(),
                update: Status::Unknown,
                tabs: Vec::new(),
                active: 0,
                window: WindowState {
                    active: true,
                    maximized: false,
                    overhang: 0.0,
                    full_screen: false,
                    caption_buttons: SizeF {
                        width: 138.0,
                        height: 32.0,
                    },
                },
                korean: false,
                reduce_motion: false,
            },
            actions: Vec::new(),
        };
        app.tabs(1);
        app
    }

    fn open(page: Page) -> Self {
        let mut app = Self::new();
        let response = app.ui.open_panel(page);
        app.apply(&response);
        app
    }

    fn open_about(&mut self) {
        let response = self.ui.open_about();
        self.apply(&response);
    }

    fn tabs(&mut self, count: usize) {
        self.state.tabs = (0..count)
            .map(|index| TabInfo {
                title: format!("Tab number {index}"),
                attention: false,
            })
            .collect();
    }

    fn apply(&mut self, response: &Response) {
        for action in &response.actions {
            match action.clone() {
                UiAction::Change(settings) => self.state.settings = settings,
                UiAction::PreviewTheme(name) => self.state.preview = Some(name),
                UiAction::EndPreview => self.state.preview = None,
                UiAction::SelectTab(index) => self.state.active = index,
                _ => {}
            }
            self.actions.push(action.clone());
        }
    }

    fn chord(&mut self, mods: u16, key: VIRTUAL_KEY) -> Response {
        let response = self.ui.key(key.0, Mods(mods), &self.state.model());
        self.apply(&response);
        response
    }

    fn keys(&mut self, keys: &[VIRTUAL_KEY]) {
        for key in keys {
            assert!(self.chord(0, *key).consumed);
        }
    }

    fn pointer(&mut self, kind: PointerKind, (x, y): (f32, f32)) -> Response {
        let event = PointerEvent {
            kind,
            x,
            y,
            clicks: 1,
        };
        let response = self.ui.pointer(event, &self.state.model());
        self.apply(&response);
        response
    }

    fn click(&mut self, at: (f32, f32)) {
        self.pointer(PointerKind::Move, at);
        self.pointer(PointerKind::Down(MouseButton::Left), at);
        self.pointer(PointerKind::Up(MouseButton::Left), at);
    }

    /// The middle of something in the panel, after the pointer passed over `row` to show its
    /// button.
    fn find(&mut self, id: Id) -> (f32, f32) {
        let layout = self.ui.panel_layout(&self.state.model()).unwrap();
        let rect = layout.rect(id, self.ui.panel.scroll);
        rect.expect("it is on this page").center()
    }

    fn click_on(&mut self, id: Id) {
        let at = self.find(id);
        self.click(at);
    }

    fn bar(&self) -> TitleBar {
        TitleBar::new(self.ui.size, &self.state.model(), self.ui.tabs.scroll, None)
    }

    fn paint(&mut self, gfx: &Gfx, now: Instant) -> bool {
        let dc = gfx.begin();
        let size = self.ui.size;
        let moving = self.ui.paint(dc, size, &self.state.model(), now).unwrap();
        gfx.present().unwrap();
        moving
    }
}

fn gfx() -> Gfx {
    Gfx::offscreen(SIZE.width as u32, SIZE.height as u32).unwrap()
}

fn millis(count: u64) -> Duration {
    Duration::from_millis(count)
}

#[test]
fn the_look_page_works_without_a_pointer() {
    let mut app = App::open(Page::Look);
    app.keys(&[VK_RETURN, VK_DOWN, VK_DOWN, VK_RETURN, VK_ESCAPE]); // font
    app.keys(&[VK_TAB, VK_RIGHT]); // size
    app.keys(&[VK_TAB, VK_RIGHT, VK_RIGHT, VK_RIGHT]); // line height
    app.keys(&[VK_TAB, VK_LEFT]); // padding
    app.keys(&[VK_TAB, VK_DOWN]); // opacity
    app.keys(&[VK_TAB, VK_RIGHT, VK_DOWN]); // cursor
    app.keys(&[VK_TAB, VK_SPACE]); // blinking
    let expected = Settings {
        font_family: "Courier New".into(),
        font_size: 13.0,
        line_height: 1.15,
        padding: 9,
        opacity: 0.95,
        cursor: CursorShape::Bar,
        cursor_blink: false,
        ..Default::default()
    };
    assert_eq!(app.state.settings, expected);
    app.keys(&[VK_TAB, VK_TAB, VK_TAB, VK_TAB]); // defaults, close button, pages, font
    app.keys(&[VK_RETURN, VK_HOME, VK_RETURN]);
    assert_eq!(app.state.settings.font_family, "");
}

#[test]
fn the_terminal_page_works_without_a_pointer() {
    let mut app = App::open(Page::Terminal);
    app.keys(&[VK_RETURN, VK_DOWN, VK_DOWN, VK_RETURN, VK_ESCAPE]); // shell
    app.keys(&[VK_TAB, VK_RETURN]); // start folder
    assert_eq!(app.actions.last(), Some(&UiAction::PickStartFolder));
    app.keys(&[VK_TAB, VK_RIGHT, VK_PRIOR]); // scrollback
    app.keys(&[VK_TAB, VK_LEFT]); // bell
    app.keys(&[VK_TAB, VK_RIGHT]); // right click
    app.keys(&[VK_TAB, VK_SPACE]); // copy on select
    app.keys(&[VK_TAB, VK_RETURN]); // ask before pasting
    app.keys(&[VK_TAB, VK_LEFT]); // restore window
    app.keys(&[VK_TAB, VK_SPACE]); // ask before closing
    app.keys(&[VK_TAB, VK_SPACE]); // look for new versions
    let expected = Settings {
        shell: Some("cmd.exe".into()),
        scrollback_lines: 21_000,
        bell: Bell::Off,
        right_click: RightClick::Paste,
        copy_on_select: true,
        confirm_multiline_paste: false,
        restore_window: false,
        confirm_close: false,
        check_updates: false,
        ..Default::default()
    };
    assert_eq!(app.state.settings, expected);

    app.state.settings.start_dir = Some(PathBuf::from("C:/work"));
    app.ui.open_panel(Page::Terminal);
    app.keys(&[VK_TAB, VK_DELETE]);
    assert_eq!(app.state.settings.start_dir, None);
}

#[test]
fn values_stop_at_their_limits() {
    let mut app = App::open(Page::Look);
    app.keys(&[VK_TAB, VK_END, VK_RIGHT]);
    assert_eq!(app.state.settings.font_size, 72.0);
    app.keys(&[VK_TAB, VK_HOME, VK_LEFT]);
    assert_eq!(app.state.settings.line_height, 0.8);
    app.keys(&[VK_TAB, VK_END, VK_RIGHT]);
    assert_eq!(app.state.settings.padding, 64);
    app.keys(&[VK_TAB, VK_HOME, VK_LEFT]);
    assert_eq!(app.state.settings.opacity, 0.3);

    // A hand-written value between two steps goes to the next one.
    app.state.settings.font_size = 12.5;
    app.ui.open_panel(Page::Look);
    app.keys(&[VK_TAB, VK_LEFT]);
    assert_eq!(app.state.settings.font_size, 12.0);
}

#[test]
fn arrows_try_a_theme_and_enter_keeps_it() {
    let mut app = App::open(Page::Theme);
    app.keys(&[VK_DOWN]);
    assert_eq!(app.actions, [UiAction::PreviewTheme("moa Light".into())]);
    app.keys(&[VK_DOWN, VK_UP, VK_DOWN, VK_RETURN]);
    assert_eq!(app.state.settings.theme, "Imported 1");
    assert_eq!(app.state.preview, None);
    assert!(app.ui.panel_open());
    // The saved theme stays when the panel closes.
    app.keys(&[VK_ESCAPE]);
    assert!(!app.ui.panel_open());
    assert_eq!(app.state.settings.theme, "Imported 1");
}

#[test]
fn escape_goes_back_to_the_saved_theme() {
    let mut app = App::open(Page::Theme);
    app.keys(&[VK_DOWN, VK_DOWN]);
    assert_eq!(app.state.preview.as_deref(), Some("Imported 1"));
    app.keys(&[VK_ESCAPE]);
    assert!(!app.ui.panel_open());
    assert_eq!(app.state.preview, None);
    assert_eq!(app.state.settings, Settings::default());
}

#[test]
fn no_way_out_leaves_a_preview_behind() {
    let ways: [fn(&mut App); 5] = [
        |app| app.keys(&[VK_TAB]),
        |app| app.click_on(Id::ClosePanel),
        |app| app.click_on(Id::Pages),
        |app| {
            let response = app.ui.close_panel();
            app.apply(&response);
        },
        |app| {
            let response = app.ui.open_panel(Page::Look);
            app.apply(&response);
        },
    ];
    for (index, leave) in ways.into_iter().enumerate() {
        let mut app = App::open(Page::Theme);
        app.keys(&[VK_DOWN]);
        assert!(app.state.preview.is_some());
        leave(&mut app);
        assert_eq!(app.state.preview, None, "way {index}");
        assert_eq!(app.state.settings, Settings::default(), "way {index}");
    }
}

#[test]
fn a_click_chooses_a_theme() {
    let mut app = App::open(Page::Theme);
    app.click_on(Id::Theme(1));
    assert_eq!(app.state.settings.theme, "moa Light");
    // Choosing it again changes nothing, so nothing is saved.
    app.actions.clear();
    app.click_on(Id::Theme(1));
    assert_eq!(app.actions, []);
}

#[test]
fn only_imported_themes_can_be_removed() {
    let mut app = App::open(Page::Theme);
    app.keys(&[VK_DELETE, VK_DOWN, VK_DELETE]);
    assert_eq!(app.actions, [UiAction::PreviewTheme("moa Light".into())]);
    app.keys(&[VK_DOWN, VK_DELETE]);
    let removed = UiAction::RemoveTheme("Imported 1".into());
    assert_eq!(app.actions.last(), Some(&removed));
    assert_eq!(app.state.preview, None);

    let mut app = App::open(Page::Theme);
    let row = app.find(Id::Theme(2));
    app.pointer(PointerKind::Move, row);
    app.click_on(Id::RemoveTheme(2));
    assert_eq!(app.actions, [removed]);
}

#[test]
fn the_import_button_and_the_link_work() {
    let mut app = App::open(Page::Theme);
    app.click_on(Id::Import);
    app.click_on(Id::Site);
    app.keys(&[VK_RETURN]);
    let site = UiAction::OpenThemeSite;
    assert_eq!(app.actions, [UiAction::ImportThemes, site.clone(), site]);
    let link = app.find(Id::Site);
    let response = app.pointer(PointerKind::Move, link);
    assert_eq!(response.cursor, Some(PointerShape::Hand));
}

#[test]
fn a_new_shortcut_is_recorded() {
    let chord = |app: &App, action| app.state.settings.keys.chord(action);
    let mut app = App::open(Page::Shortcuts);
    app.keys(&[VK_DOWN, VK_RETURN]);
    // Holding the modifiers first must not end the recording, and neither do plain letters.
    app.chord(Mods::CTRL, VK_CONTROL);
    app.keys(&[VK_K]);
    app.chord(Mods::CTRL | Mods::SHIFT, VK_T);
    assert_eq!(chord(&app, Action::NewWindow), Chord::parse("ctrl+shift+t"));
    assert_eq!(chord(&app, Action::NewTab), None);
    let taken = |app: &App| {
        let layout = app.ui.panel_layout(&app.state.model()).unwrap();
        match &layout.item(Id::Shortcut(1)).unwrap().kind {
            widgets::Kind::Shortcut { note, .. } => note.clone(),
            _ => unreachable!(),
        }
    };
    assert_eq!(taken(&app), "Taken from “New tab”.");

    app.keys(&[VK_RETURN, VK_BACK]);
    assert_eq!(chord(&app, Action::NewWindow), None);
    app.keys(&[VK_RETURN, VK_ESCAPE]);
    assert_eq!(chord(&app, Action::NewWindow), None);
    assert!(app.ui.panel_open());

    // Tab goes on to the reset button of the row.
    app.keys(&[VK_TAB, VK_RETURN]);
    let info = Action::NewWindow.info();
    assert_eq!(chord(&app, Action::NewWindow), Some(info.default));
    app.click_on(Id::ResetShortcut(0));
    assert_eq!(app.state.settings, Settings::default());
}

#[test]
fn every_action_can_get_a_shortcut_from_the_keyboard() {
    for (row, info) in ACTIONS.iter().enumerate() {
        let mut app = App::open(Page::Shortcuts);
        app.keys(&vec![VK_DOWN; row]);
        app.keys(&[VK_RETURN]);
        app.chord(Mods::CTRL | Mods::ALT, VK_J);
        let chord = app.state.settings.keys.chord(info.action);
        assert_eq!(chord, Chord::parse("ctrl+alt+j"), "{}", info.name);
    }
}

#[test]
fn an_open_panel_has_the_keyboard() {
    let mut app = App::open(Page::Look);
    assert!(app.chord(0, VK_A).consumed);
    assert!(app.chord(Mods::CTRL, VK_V).consumed);
    assert_eq!(app.actions, []);
    app.chord(Mods::CTRL | Mods::SHIFT, VK_T);
    assert_eq!(app.actions, [UiAction::Run(Action::NewTab)]);
    assert!(!app.chord(Mods::ALT, VK_F4).consumed);
    assert!(app.chord(Mods::CTRL, VK_OEM_COMMA).consumed);
    assert!(!app.ui.panel_open());
    assert!(!app.chord(0, VK_A).consumed);
}

#[test]
fn a_choice_moves_the_check_mark_and_the_list_stays() {
    type Step = fn(&mut App, usize);
    let click: Step = |app, row| app.click_on(Id::Choice(row));
    let scroll_to: Step = |app, row| {
        let list = app.ui.panel_layout(&app.state.model()).unwrap().viewport;
        app.pointer(PointerKind::Wheel(100.0), list.center());
        while !list
            .inset(0.0, 20.0)
            .contains(list.center().0, app.find(Id::Choice(row)).1)
        {
            app.pointer(PointerKind::Wheel(-1.0), list.center());
        }
    };
    let walk_to: Step = |app, row| {
        app.keys(&[VK_HOME]);
        app.keys(&vec![VK_DOWN; row]);
    };
    let ways: [(Step, Step); 3] = [
        (scroll_to, click),
        (walk_to, |app, _| app.keys(&[VK_RETURN])),
        (walk_to, |app, _| app.keys(&[VK_SPACE])),
    ];
    let checked = |app: &App| -> Vec<Id> {
        let layout = app.ui.panel_layout(&app.state.model()).unwrap();
        let [_, (_, content), _] = layout.groups();
        let chosen =
            |item: &&widgets::Item| matches!(item.kind, widgets::Kind::Choice { chosen: true, .. });
        content
            .iter()
            .filter(chosen)
            .filter_map(|item| item.id)
            .collect()
    };
    let focused = |app: &App| {
        let layout = app.ui.panel_layout(&app.state.model()).unwrap();
        app.ui.panel.focus_rect(&layout).map(|(id, _)| id)
    };
    let title = |app: &App| app.ui.panel_title(&app.state.model());

    let fonts = [(30, "Font 30"), (28, "Font 28"), (0, "")];
    let shells = [(2, "cmd.exe"), (1, "pwsh.exe"), (0, "")];
    for (page, field, name, choices) in [
        (Page::Look, Field::Font, "Font", fonts),
        (Page::Terminal, Field::Shell, "Shell", shells),
    ] {
        for (way, (reach, choose)) in ways.into_iter().enumerate() {
            let mut app = App::open(page);
            app.state.fonts = (1..=40).map(|number| format!("Font {number}")).collect();
            app.click_on(Id::Field(field));
            for (row, value) in choices {
                let context = format!("{name}, row {row}, way {way}");
                reach(&mut app, row);
                let place = app.find(Id::Choice(row));
                app.actions.clear();
                // The second time, nothing is left to change.
                for _ in 0..2 {
                    choose(&mut app, row);
                    assert_eq!(title(&app), Some(name), "{context}");
                    let settings = &app.state.settings;
                    let set = match field {
                        Field::Font => settings.font_family.as_str(),
                        _ => settings.shell.as_deref().unwrap_or_default(),
                    };
                    assert_eq!(set, value, "{context}");
                    assert_eq!(checked(&app), [Id::Choice(row)], "{context}");
                    assert_eq!(app.find(Id::Choice(row)), place, "{context}");
                    assert_eq!(focused(&app), Some(Id::Choice(row)), "{context}");
                    assert_eq!(app.actions.len(), 1, "{context}");
                }
            }
            app.keys(&[VK_ESCAPE]);
            assert_eq!(focused(&app), Some(Id::Field(field)), "{name}, way {way}");
        }
    }
}

#[test]
fn a_list_goes_back_to_its_page_but_the_shortcut_closes_it() {
    let ways: [fn(&mut App); 3] = [
        |app| app.keys(&[VK_ESCAPE]),
        |app| app.click_on(Id::Back),
        |app| _ = app.chord(Mods::CTRL, VK_OEM_COMMA),
    ];
    let title = |app: &App| app.ui.panel_title(&app.state.model());
    for (page, name, list) in [
        (Page::Look, "Look", "Font"),
        (Page::Terminal, "Terminal", "Shell"),
    ] {
        for (index, leave) in ways.into_iter().enumerate() {
            let mut app = App::open(page);
            app.keys(&[VK_RETURN]);
            assert_eq!(title(&app), Some(list));
            leave(&mut app);
            assert_eq!(title(&app), (index < 2).then_some(name), "way {index}");
        }
    }
}

#[test]
fn the_keyboard_moves_between_the_panel_and_the_terminal() {
    let mut app = App::open(Page::Look);
    let terminal = (100.0, 300.0);
    let panel = app.ui.panel_layout(&app.state.model()).unwrap().frame;
    let border = (panel.x + 3.0, panel.y + 3.0);
    let new_tab = app.bar().new_tab.center();
    let ways = [
        (Some(terminal), false),
        (Some(border), true),
        (Some(new_tab), false),
        // The shortcut.
        (None, true),
        (None, false),
    ];
    for (index, (click, to_panel)) in ways.into_iter().enumerate() {
        match click {
            Some(at) => app.click(at),
            None => assert!(app.ui.switch_keys()),
        }
        assert_eq!(app.ui.panel_has_keys(), to_panel, "way {index}");
        assert_eq!(app.chord(0, VK_A).consumed, to_panel, "way {index}");
        assert!(app.ui.panel_open(), "way {index}");
    }
    app.ui.close_panel();
    assert!(!app.ui.panel_has_keys());
    assert!(!app.ui.switch_keys());
    app.ui.open_panel(Page::Look);
    assert!(app.ui.panel_has_keys());
}

#[test]
fn a_panel_over_the_whole_window_keeps_the_keyboard() {
    let mut app = App::open(Page::Look);
    app.click((100.0, 300.0));
    app.ui.size.width = 480.0;
    assert!(app.ui.panel_has_keys());
    app.ui.switch_keys();
    app.click((3.0, 300.0));
    assert!(app.ui.panel_has_keys());
    app.ui.size.width = SIZE.width;
    assert!(!app.ui.panel_has_keys());
}

#[test]
fn a_wider_window_leaves_the_keyboard_where_it_was() {
    let mut app = App::open(Page::Shortcuts);
    app.keys(&[VK_RETURN]);
    app.ui.size.width = 480.0;
    // Neither can do anything while there is no terminal to see.
    assert!(app.ui.switch_keys());
    app.click((3.0, 300.0));
    app.ui.size.width = SIZE.width;
    assert!(app.ui.panel_has_keys());
    // It is still recording.
    app.chord(Mods::CTRL | Mods::ALT, VK_J);
    let chord = app.state.settings.keys.chord(ACTIONS[0].action);
    assert_eq!(chord, Chord::parse("ctrl+alt+j"));
}

#[test]
fn a_theme_on_trial_stays_while_the_terminal_has_the_keyboard() {
    let mut app = App::open(Page::Theme);
    app.keys(&[VK_DOWN]);
    app.click((100.0, 300.0));
    assert_eq!(app.state.preview.as_deref(), Some("moa Light"));
    app.ui.switch_keys();
    app.keys(&[VK_DOWN]);
    assert_eq!(app.state.preview.as_deref(), Some("Imported 1"));
    app.click((100.0, 300.0));
    let response = app.ui.close_panel();
    app.apply(&response);
    assert_eq!(app.state.preview, None);
}

#[test]
fn leaving_for_the_terminal_ends_a_recording() {
    let mut app = App::open(Page::Shortcuts);
    app.keys(&[VK_RETURN]);
    app.click((100.0, 300.0));
    app.ui.switch_keys();
    app.chord(Mods::CTRL | Mods::ALT, VK_J);
    assert_eq!(app.state.settings, Settings::default());
}

fn all_changed() -> Settings {
    let mut keys = Settings::default().keys;
    keys.set(Action::NewTab, Chord::parse("ctrl+alt+j"));
    Settings {
        theme: "moa Light".into(),
        font_family: "Consolas".into(),
        font_size: 20.0,
        line_height: 1.5,
        padding: 3,
        opacity: 0.5,
        cursor: CursorShape::Bar,
        cursor_blink: false,
        shell: Some("cmd.exe".into()),
        start_dir: Some(PathBuf::from("C:/work")),
        scrollback_lines: 5000,
        bell: Bell::Sound,
        copy_on_select: true,
        right_click: RightClick::Paste,
        confirm_multiline_paste: false,
        restore_window: false,
        confirm_close: false,
        check_updates: false,
        window: None,
        keys,
    }
}

#[test]
fn the_pages_together_hold_every_setting() {
    let default = Settings::default();
    let mut settings = all_changed();
    for page in PAGES {
        let next = with_page(page, &settings, &default);
        assert_ne!(next, settings, "{page:?}");
        settings = next;
    }
    assert_eq!(settings, default);
    // And no setting is on two pages.
    for page in PAGES {
        let reset = with_page(page, &all_changed(), &default);
        assert_eq!(with_page(page, &reset, &all_changed()), all_changed());
    }
}

#[test]
fn a_page_goes_back_to_its_defaults() {
    for page in [Page::Look, Page::Terminal, Page::Shortcuts] {
        // Nothing to go back from.
        let mut app = App::open(page);
        app.state.settings.theme = "moa Light".into();
        app.click_on(Id::ResetPage);
        assert_eq!(app.actions, [], "{page:?}");

        app.state.settings = all_changed();
        app.click_on(Id::ResetPage);
        assert_eq!(app.actions, [UiAction::ResetPage(page)]);

        let mut app = App::open(page);
        app.state.settings = all_changed();
        // The last stop, before the close button.
        app.keys(&[VK_HOME]);
        app.actions.clear();
        while app.actions.is_empty() {
            app.keys(&[VK_TAB]);
            let layout = app.ui.panel_layout(&app.state.model()).unwrap();
            if app.ui.panel.focus_rect(&layout).unwrap().0 == Id::ResetPage {
                app.keys(&[VK_RETURN]);
            }
        }
        assert_eq!(app.actions, [UiAction::ResetPage(page)]);
    }
}

#[test]
fn a_second_enter_on_a_restored_page_does_nothing() {
    for page in [Page::Look, Page::Terminal, Page::Shortcuts] {
        let mut app = App::open(page);
        app.state.settings = all_changed();
        let focused = |app: &App| {
            let layout = app.ui.panel_layout(&app.state.model()).unwrap();
            app.ui.panel.focus_rect(&layout).unwrap().0
        };
        while focused(&app) != Id::ResetPage {
            app.keys(&[VK_TAB]);
        }
        app.keys(&[VK_RETURN]);
        let restored = with_page(page, &app.state.settings, &Settings::default());
        app.state.settings = restored.clone();
        let view = app.ui.panel.view_index();
        app.keys(&[VK_RETURN, VK_SPACE]);
        assert_eq!(app.ui.panel.view_index(), view, "{page:?}");
        assert_eq!(focused(&app), Id::ResetPage, "{page:?}");
        app.click_on(Id::ResetPage);
        // Nothing is recording this.
        app.chord(Mods::CTRL | Mods::ALT, VK_K);
        assert_eq!(app.state.settings, restored, "{page:?}");
        assert_eq!(app.actions, [UiAction::ResetPage(page)]);
    }
}

#[test]
fn a_button_with_nothing_to_do_does_not_light_up() {
    let gfx = gfx();
    for (font_size, lights_up) in [(20.0, true), (12.0, false)] {
        let mut app = App::open(Page::Look);
        app.state.settings.font_size = font_size;
        let at = app.find(Id::ResetPage);
        let start = Instant::now();
        app.paint(&gfx, start);
        app.paint(&gfx, start + millis(500));
        let before = gfx.pixels().unwrap();
        app.pointer(PointerKind::Move, at);
        app.paint(&gfx, start + millis(510));
        app.paint(&gfx, start + millis(1000));
        assert_eq!(gfx.pixels().unwrap() != before, lights_up);
    }
}

#[test]
fn tab_goes_around_inside_the_panel() {
    for page in PAGES {
        let mut app = App::open(page);
        let focused = |app: &App| {
            let layout = app.ui.panel_layout(&app.state.model()).unwrap();
            let (id, rect) = app.ui.panel.focus_rect(&layout).unwrap();
            let visible = layout.frame;
            assert!(rect.y >= visible.y && rect.bottom() <= visible.bottom());
            id
        };
        let first = focused(&app);
        let mut seen = vec![first];
        loop {
            app.keys(&[VK_TAB]);
            let id = focused(&app);
            if id == first {
                break;
            }
            assert!(!seen.contains(&id), "{page:?}: {id:?} came twice");
            seen.push(id);
        }
        assert!(seen.contains(&Id::ClosePanel) && seen.contains(&Id::Pages));
        for id in seen.iter().rev() {
            app.chord(Mods::SHIFT, VK_TAB);
            assert_eq!(focused(&app), *id);
        }
        assert!(app.ui.panel_open());
    }
}

#[test]
fn the_panel_reopens_on_the_last_page() {
    let mut app = App::open(Page::Theme);
    app.chord(Mods::SHIFT, VK_TAB);
    app.keys(&[VK_RIGHT, VK_RIGHT, VK_ESCAPE]);
    assert_eq!(app.ui.last_page(), Page::Terminal);
}

#[test]
fn a_slider_follows_the_pointer() {
    let mut app = App::open(Page::Look);
    let (x, y) = app.find(Id::Field(Field::Opacity));
    app.pointer(PointerKind::Move, (x, y));
    app.pointer(PointerKind::Down(MouseButton::Left), (x, y));
    let half = app.state.settings.opacity;
    assert!((0.4..0.9).contains(&half), "{half}");
    app.pointer(PointerKind::Move, (0.0, 0.0));
    assert_eq!(app.state.settings.opacity, 0.3);
    app.pointer(PointerKind::Move, (5000.0, 0.0));
    assert_eq!(app.state.settings.opacity, 1.0);
    app.pointer(PointerKind::Up(MouseButton::Left), (5000.0, 0.0));
    app.pointer(PointerKind::Move, (0.0, y));
    assert_eq!(app.state.settings.opacity, 1.0);
}

#[test]
fn letting_go_somewhere_else_does_nothing() {
    let mut app = App::open(Page::Theme);
    let at = app.find(Id::Import);
    app.pointer(PointerKind::Move, at);
    app.pointer(PointerKind::Down(MouseButton::Left), at);
    app.pointer(PointerKind::Up(MouseButton::Left), (at.0, at.1 - 100.0));
    assert_eq!(app.actions, []);
}

#[test]
fn a_drag_that_began_in_the_terminal_stays_there() {
    let mut app = App::open(Page::Theme);
    let over_panel = app.find(Id::Theme(0));
    let down = app.pointer(PointerKind::Down(MouseButton::Left), (100.0, 300.0));
    let moved = app.pointer(PointerKind::Move, over_panel);
    let up = app.pointer(PointerKind::Up(MouseButton::Left), over_panel);
    assert!(!down.consumed && !moved.consumed && !up.consumed);
    assert!(app.pointer(PointerKind::Move, over_panel).consumed);
}

#[test]
fn tabs_select_and_close() {
    let mut app = App::new();
    app.tabs(3);
    let bar = app.bar();
    app.click(bar.tabs[1].center());
    assert_eq!(app.actions, [UiAction::SelectTab(1)]);
    let at = bar.tabs[2].center();
    app.pointer(PointerKind::Move, at);
    app.pointer(PointerKind::Down(MouseButton::Middle), at);
    app.pointer(PointerKind::Up(MouseButton::Middle), at);
    app.click((bar.tabs[0].right() - 14.0, 16.0));
    app.click(bar.new_tab.center());
    app.click(bar.more.center());
    let asked = &app.actions[1..];
    assert!(
        matches!(
            asked,
            [
                UiAction::CloseTab(2),
                UiAction::CloseTab(0),
                UiAction::Run(Action::NewTab),
                UiAction::ShowMenu { .. }
            ]
        ),
        "{asked:?}"
    );
}

#[test]
fn many_tabs_scroll_and_the_active_one_stays_visible() {
    let gfx = gfx();
    let mut app = App::new();
    app.tabs(30);
    let now = Instant::now();
    for active in [29, 0, 14] {
        app.state.active = active;
        app.paint(&gfx, now);
        let bar = app.bar();
        let tab = bar.tabs[active];
        assert!(tab.width >= 80.0);
        assert!(tab.x >= bar.strip.x && tab.right() <= bar.strip.right());
    }
    let before = app.bar().tabs[0].x;
    let over_tabs = (100.0, 16.0);
    app.pointer(PointerKind::Move, over_tabs);
    assert!(app.pointer(PointerKind::Wheel(-1.0), over_tabs).consumed);
    assert!(app.bar().tabs[0].x < before);
    let over_terminal = app.pointer(PointerKind::Wheel(-1.0), (100.0, 300.0));
    assert!(!over_terminal.consumed);
}

/// The first column of the title bar that is not empty.
fn first_ink(gfx: &Gfx) -> usize {
    let image = gfx.pixels().unwrap();
    let pixels = image.rgba.as_chunks::<4>().0;
    let width = image.width as usize;
    let empty = |x: usize| (0..32).all(|y| pixels[y * width + x] == pixels[0]);
    (0..width).find(|x| !empty(*x)).unwrap()
}

#[test]
fn a_lone_title_glides_to_its_tab_when_the_second_one_opens() {
    let gfx = gfx();
    for title in [
        "moa",
        "A title that is much too long for the width of one tab",
    ] {
        let open_second = |app: &mut App| {
            app.tabs(2);
            app.state.tabs[0].title = title.into();
            app.state.active = 1;
        };
        let mut settled = App::new();
        open_second(&mut settled);
        assert!(!settled.paint(&gfx, Instant::now()));
        let end = gfx.pixels().unwrap();

        let mut app = App::new();
        app.state.tabs[0].title = title.into();
        let start = Instant::now();
        app.paint(&gfx, start);
        let alone = first_ink(&gfx);
        open_second(&mut app);
        app.paint(&gfx, start);
        let mut last = first_ink(&gfx);
        // The letters in a tab are a little thinner.
        assert!(last.abs_diff(alone) <= 1, "{title}: {alone} to {last}");
        for time in (20..200).step_by(20) {
            assert!(app.paint(&gfx, start + millis(time)));
            let x = first_ink(&gfx);
            assert!(x <= last, "{title}: {last} to {x} after {time} ms");
            last = x;
        }
        assert!(!app.paint(&gfx, start + millis(200)));
        assert!(gfx.pixels().unwrap() == end, "{title}");
    }
}

/// The first and the last column with letters, left of the buttons in the title bar.
fn letters(gfx: &Gfx, app: &App) -> (usize, usize) {
    let image = gfx.pixels().unwrap();
    let pixels = image.rgba.as_chunks::<4>().0;
    let width = image.width as usize;
    let lit = |x: &usize| (0..32).any(|y| pixels[y * width + x][0] > 120);
    let mut columns = (0..app.bar().new_tab.x as usize).filter(lit);
    let first = columns.next().unwrap();
    (first, columns.next_back().unwrap())
}

/// Two tabs at rest, of which the one with this title stays and is active.
fn before_closing(gfx: &Gfx, title: &str, closed: usize, now: Instant) -> App {
    let mut app = App::new();
    app.state.reduce_motion = true;
    app.tabs(2);
    app.state.active = 1 - closed;
    app.state.tabs[1 - closed].title = title.into();
    app.state.tabs[closed].title.clear();
    app.paint(gfx, now);
    app.state.reduce_motion = false;
    app
}

fn close_tab(app: &mut App, closed: usize) {
    app.state.tabs.remove(closed);
    app.state.active = 0;
    app.ui.tab_closed(closed);
}

#[test]
fn a_tab_glides_to_its_lone_title_when_the_other_one_closes() {
    // Only the title bar, because reading whole pictures takes long.
    let gfx = Gfx::offscreen(SIZE.width as u32, 32).unwrap();
    let long = "A title that is much too long for the width of one tab";
    // Fits in a tab, but only just.
    let mut full = String::new();
    while Text::new().unwrap().width(&full, draw::Type::Strong) < 203.0 {
        full.push('i');
    }
    for title in ["moa", &full, long, &long.repeat(4)] {
        let mut alone = App::new();
        alone.state.tabs[0].title = title.into();
        let start = Instant::now();
        alone.paint(&gfx, start);
        let end = gfx.pixels().unwrap();
        let goal = letters(&gfx, &alone);
        for closed in [0, 1] {
            let case = format!("{title}, without tab {closed}");
            let mut app = before_closing(&gfx, title, closed, start);
            let tab = app.bar().tabs[1 - closed];
            let old = letters(&gfx, &app);
            // The color of a row above the letters.
            let row = |x: usize| {
                let image = gfx.pixels().unwrap();
                let at = (5 * image.width as usize + x) * 4;
                image.rgba[at..at + 3].to_vec()
            };
            let edges = [tab.x as usize + 8, tab.right() as usize - 9];
            let (bar, raised) = (row(0), row(edges[0]));
            assert_ne!(bar, raised);

            close_tab(&mut app, closed);
            assert!(app.paint(&gfx, start));
            assert_eq!(edges.map(row), [raised.clone(), raised], "{case}");
            let outside = [tab.x as usize - 1, tab.right() as usize];
            assert_eq!(outside.map(row), [bar.clone(), bar.clone()], "{case}");
            let first = letters(&gfx, &app);
            // The letters in a tab are a little thinner.
            assert!(first.0.abs_diff(old.0) <= 1, "{case}: {old:?} to {first:?}");
            let (x, y) = tab.center();
            assert!(app.ui.caption_at(x, y, &app.state.model()), "{case}");

            let mut last = first;
            let mut weight = u32::MAX;
            for time in (20..200).step_by(20) {
                assert!(app.paint(&gfx, start + millis(time)), "{case}");
                let now = letters(&gfx, &app);
                let step = format!("{case}: {last:?} to {now:?} after {time} ms");
                let onward = |from: usize, to: usize, goal: usize| {
                    (from.min(goal)..=from.max(goal)).contains(&to)
                };
                assert!(onward(last.0, now.0, goal.0), "{step}");
                if title == "moa" || title == full {
                    let width = |(first, last): (usize, usize)| last - first;
                    assert!(width(now).abs_diff(width(goal)) <= 1, "{step}");
                }
                // Just before the title, where its background is.
                let color = row(now.0 - 4);
                let pairs = color.iter().zip(&bar);
                let left: u32 = pairs.map(|(a, b)| u32::from(a.abs_diff(*b))).sum();
                // Each of the three colors may round either way.
                assert!(left <= weight.saturating_add(3), "{step}");
                if time == 20 {
                    assert!(left > 0 && now.0 != first.0 && now.0 != goal.0, "{step}");
                }
                (last, weight) = (now, left);
            }
            assert!(weight <= 3, "{case}: {weight}");
            assert!(last.0.abs_diff(goal.0) <= 1, "{case}");
            assert!(!app.paint(&gfx, start + millis(200)), "{case}");
            assert!(gfx.pixels().unwrap() == end, "{case}");

            let mut still = before_closing(&gfx, title, closed, start);
            still.state.reduce_motion = true;
            close_tab(&mut still, closed);
            assert!(!still.paint(&gfx, start), "{case}");
            assert!(gfx.pixels().unwrap() == end, "{case}");
        }
    }
}

#[test]
fn a_second_tab_can_close_and_open_again_on_its_way() {
    let gfx = gfx();
    let mut app = App::new();
    let mut now = Instant::now();
    app.paint(&gfx, now);
    let rest = letters(&gfx, &app).0;
    for opens in [true, false, true, false] {
        let before = letters(&gfx, &app).0;
        if opens {
            app.tabs(2);
            app.state.active = 1;
        } else {
            close_tab(&mut app, 1);
        }
        app.paint(&gfx, now);
        let after = letters(&gfx, &app).0;
        assert!(after.abs_diff(before) <= 1, "{before} to {after}");
        now += millis(40);
        assert!(app.paint(&gfx, now));
        let later = letters(&gfx, &app).0;
        assert!(if opens { later < after } else { later > after });
        assert!(later < rest);
    }
}

#[test]
fn the_window_drags_from_the_empty_title_bar_only() {
    let mut app = App::new();
    let bar = app.bar();
    let at = |app: &App, (x, y): (f32, f32)| app.ui.caption_at(x, y, &app.state.model());
    assert!(at(&app, (SIZE.width / 2.0, 16.0)));
    assert!(!at(&app, bar.new_tab.center()));
    assert!(!at(&app, bar.more.center()));
    assert!(!at(&app, (SIZE.width - 20.0, 16.0)));
    assert!(!at(&app, (300.0, 40.0)));
    app.tabs(30);
    let bar = app.bar();
    assert!(!at(&app, bar.tabs[2].center()));
    assert!(at(&app, (bar.new_tab.x - 12.0, 16.0)));
    app.state.window.full_screen = true;
    assert!(!at(&app, (300.0, 16.0)));
}

#[test]
fn the_part_above_the_screen_only_moves_everything_down() {
    const OVERHANG: u32 = 8;
    let (mut gfx, now) = (gfx(), Instant::now());
    for (tabs, hint) in [
        (1, None),
        (3, None),
        (30, None),
        (1, Some(DropHint::PastePath)),
    ] {
        let mut app = App::open(Page::Look);
        app.tabs(tabs);
        app.state.active = tabs / 2;
        app.state.reduce_motion = true;
        app.ui.set_drop_hint(hint);
        app.paint(&gfx, now);
        let before = gfx.pixels().unwrap();

        app.ui.size.height += OVERHANG as f32;
        app.state.window.overhang = OVERHANG as f32;
        app.state.window.caption_buttons.height += OVERHANG as f32;
        gfx.resize(before.width, before.height + OVERHANG).unwrap();
        app.paint(&gfx, now);
        let hidden = (before.width * OVERHANG * 4) as usize;
        let same = gfx.pixels().unwrap().rgba[hidden..] == before.rgba;
        assert!(same, "{tabs} tabs, {hint:?}");
        gfx.resize(before.width, before.height).unwrap();
    }
}

#[test]
fn nothing_covers_the_caption_buttons() {
    let gfx = gfx();
    // At normal size and maximized. Maximized, the buttons reach further down than Windows says.
    for overhang in [0.0, 8.0] {
        let mut app = App::new();
        app.state.window.overhang = overhang;
        app.state.window.caption_buttons.height = 30.0;
        app.paint(&gfx, Instant::now());
        let image = gfx.pixels().unwrap();
        let bar = app.bar().rect;
        let corner = bar.width - app.state.window.caption_buttons.width;
        for y in 0..bar.height as usize {
            let row = &image.rgba.as_chunks::<4>().0[y * image.width as usize..];
            let painted = |x: &usize| row[*x][3] != 0;
            let width = (0..image.width as usize).take_while(painted).count();
            assert_eq!(width, corner as usize, "row {y}, overhang {overhang}");
        }
    }
}

#[test]
fn the_scroll_thumb_can_be_dragged() {
    let mut app = App::new();
    app.ui.set_scroll(Scrollbar {
        total: 1000,
        offset: 960,
        len: 40,
    });
    let right = SIZE.width - 6.0;
    let grip = (right, SIZE.height - 20.0);
    app.pointer(PointerKind::Move, grip);
    assert!(
        app.pointer(PointerKind::Down(MouseButton::Left), grip)
            .consumed
    );
    app.pointer(PointerKind::Move, (right, 0.0));
    assert_eq!(app.actions, [UiAction::ScrollTo(0)]);
    app.pointer(PointerKind::Up(MouseButton::Left), (right, 0.0));
    // Everything is in view.
    app.ui.set_scroll(Scrollbar {
        total: 40,
        offset: 0,
        len: 40,
    });
    assert!(!app.pointer(PointerKind::Move, grip).consumed);
}

#[test]
fn a_banner_leaves_after_six_seconds_unless_the_pointer_is_on_it() {
    let gfx = gfx();
    let mut app = App::new();
    let banner = Banner {
        text: "Theme applied".into(),
        buttons: vec![("Undo".into(), BannerAction::Undo)],
        kind: BannerKind::Info,
    };
    let start = Instant::now();
    let on_banner = (SIZE.width / 2.0, SIZE.height - 36.0);
    let outside = (100.0, 100.0);

    app.ui.show_banner(banner.clone());
    app.paint(&gfx, start);
    app.paint(&gfx, start + millis(200));
    assert_eq!(app.ui.wake_at(), Some(start + millis(6000)));
    assert!(app.pointer(PointerKind::Move, on_banner).consumed);
    app.paint(&gfx, start + millis(20_000));
    app.paint(&gfx, start + millis(21_000));
    assert!(app.pointer(PointerKind::Move, on_banner).consumed);
    app.pointer(PointerKind::Move, outside);
    app.paint(&gfx, start + millis(21_000));
    app.paint(&gfx, start + millis(26_900));
    assert!(app.ui.banner_layout(&app.state.model()).is_some());
    assert!(app.paint(&gfx, start + millis(27_100)));
    assert!(!app.paint(&gfx, start + millis(27_400)));
    assert!(!app.pointer(PointerKind::Move, on_banner).consumed);

    app.ui.show_banner(banner);
    let layout = app.ui.banner_layout(&app.state.model()).unwrap();
    app.click(layout.buttons[0].center());
    let undo = UiAction::Banner(BannerAction::Undo);
    assert_eq!(app.actions, [undo]);
}

fn update_question() -> Banner {
    Banner {
        text: "moa 0.2.0 is available. Download and run the setup file to update.".into(),
        buttons: vec![
            ("Later".into(), BannerAction::Dismiss),
            ("Open download page".into(), BannerAction::Update),
        ],
        kind: BannerKind::Question,
    }
}

#[test]
fn a_question_waits_for_its_answer() {
    let gfx = gfx();
    for (index, answer) in [BannerAction::Dismiss, BannerAction::Update]
        .into_iter()
        .enumerate()
    {
        let mut app = App::new();
        let start = Instant::now();
        app.ui.show_banner(update_question());
        app.paint(&gfx, start);
        app.paint(&gfx, start + millis(200));
        assert!(!app.paint(&gfx, start + millis(3_600_000)));
        assert_eq!(app.ui.wake_at(), None);

        let layout = app.ui.banner_layout(&app.state.model()).unwrap();
        app.click(layout.buttons[index].center());
        assert_eq!(app.actions, [UiAction::Banner(answer)]);
        app.paint(&gfx, start + millis(3_600_010));
        app.paint(&gfx, start + millis(3_600_500));
        assert!(app.ui.banner_layout(&app.state.model()).is_none());
    }
}

#[test]
fn the_notice_of_a_new_version_is_whole_at_any_size() {
    for (width, height) in SIZES {
        for korean in [true, false] {
            let what = format!("{width}x{height} {korean}");
            let strings = strings::strings(korean);
            let mut app = App::new();
            app.ui.size = SizeF { width, height };
            app.ui.show_banner(Banner {
                text: strings.update_ready.replace("{}", "10.20.30"),
                buttons: vec![
                    (strings.later.into(), BannerAction::Dismiss),
                    (strings.open_download.into(), BannerAction::Update),
                ],
                kind: BannerKind::Question,
            });
            let layout = app.ui.banner_layout(&app.state.model()).unwrap();
            let text = &app.ui.banner.as_ref().unwrap().banner.text;
            let needed = app
                .ui
                .text
                .height(text, draw::Type::Body, layout.text.width);
            assert!(layout.text.height >= needed, "{what}");
            assert!(inside(layout.text, layout.frame), "{what}");
            let [later, open] = layout.buttons[..] else {
                panic!("{what}");
            };
            assert!(!later.overlaps(open), "{what}");
            for button in [later, open] {
                assert!(inside(button, layout.frame), "{what}");
                assert!(!button.overlaps(layout.text), "{what}");
            }
        }
    }
}

#[test]
fn a_question_comes_back_after_another_banner() {
    let gfx = gfx();
    let mut app = App::new();
    let start = Instant::now();
    let shown = |app: &App| Some(app.ui.banner.as_ref()?.banner.text.clone());
    app.ui.show_banner(update_question());
    app.paint(&gfx, start);
    for text in ["First", "Second"] {
        app.ui.show_banner(Banner {
            text: text.into(),
            buttons: Vec::new(),
            kind: BannerKind::Problem,
        });
        assert_eq!(shown(&app).as_deref(), Some(text));
    }
    app.paint(&gfx, start + millis(10));
    app.paint(&gfx, start + millis(6_100));
    // Nothing else asks for the frame that shows the question again.
    assert!(app.paint(&gfx, start + millis(6_500)));
    assert_eq!(shown(&app), Some(update_question().text));
    assert!(app.paint(&gfx, start + millis(6_510)));
    assert!(!app.paint(&gfx, start + millis(6_800)));
}

#[test]
fn a_question_waits_behind_another_banner() {
    let gfx = gfx();
    let mut app = App::new();
    let start = Instant::now();
    app.ui.show_banner(Banner {
        text: "Restored the defaults".into(),
        buttons: vec![("Undo".into(), BannerAction::Undo)],
        kind: BannerKind::Info,
    });
    app.paint(&gfx, start);
    app.ui.show_banner(update_question());
    app.paint(&gfx, start + millis(5_900));
    assert!(app.ui.offers(BannerAction::Undo));
    app.paint(&gfx, start + millis(6_100));
    assert!(app.paint(&gfx, start + millis(6_500)));
    assert!(app.ui.offers(BannerAction::Update));

    // Nothing waits for a banner that is on its way out.
    app.ui.withdraw_banner(BannerAction::Update);
    app.ui.show_banner(update_question());
    assert!(app.ui.offers(BannerAction::Update));
}

#[test]
fn a_tooltip_waits_for_600_ms() {
    let gfx = gfx();
    let mut app = App::new();
    let start = Instant::now();
    let target = app.bar().new_tab.center();
    app.pointer(PointerKind::Move, target);
    app.paint(&gfx, start);
    app.paint(&gfx, start + millis(200));
    let without = gfx.pixels().unwrap();
    assert_eq!(app.ui.wake_at(), Some(start + millis(600)));
    app.paint(&gfx, start + millis(600));
    app.paint(&gfx, start + millis(900));
    assert!(gfx.pixels().unwrap() != without);
    // Pressing puts it away.
    app.pointer(PointerKind::Down(MouseButton::Left), target);
    app.paint(&gfx, start + millis(1200));
    assert!(gfx.pixels().unwrap() == without);
}

/// The size of what can be hit for every id and part, found by trying every pixel.
fn targets(area: RectF, hit: impl Fn(f32, f32) -> Option<(Id, u8)>) -> Vec<((Id, u8), RectF)> {
    let mut found: Vec<((Id, u8), RectF)> = Vec::new();
    for y in 0..area.height as i32 {
        for x in 0..area.width as i32 {
            let (x, y) = (area.x + x as f32 + 0.5, area.y + y as f32 + 0.5);
            let Some(key) = hit(x, y) else { continue };
            match found.iter_mut().find(|(id, _)| *id == key) {
                None => found.push((key, RectF::new(x - 0.5, y - 0.5, 1.0, 1.0))),
                Some((_, rect)) => {
                    let right = rect.right().max(x + 0.5);
                    rect.x = rect.x.min(x - 0.5);
                    rect.width = right - rect.x;
                    rect.height = y + 0.5 - rect.y;
                }
            }
        }
    }
    found
}

#[test]
fn everything_is_large_enough_to_hit() {
    for (width, page, search, about) in [
        (960.0, 0, false, false),
        (320.0, 0, true, false),
        (320.0, 1, false, false),
        (960.0, 2, false, false),
        (320.0, 3, false, false),
        (960.0, 0, false, true),
    ] {
        let mut app = App::open(PAGES[page]);
        if search {
            app.keys(&[VK_I]);
        }
        if about {
            app.open_about();
        }
        // Tall enough to show every row.
        app.ui.size = SizeF {
            width,
            height: 1100.0,
        };
        app.tabs(4);
        app.state.settings.start_dir = Some(PathBuf::from("C:/work"));
        app.state.settings.keys.set(Action::Copy, None);
        app.ui.hover = Some((Id::Theme(3), 0));
        let model = app.state.model();
        let layout = app.ui.panel_layout(&model).unwrap();
        let bar = app.bar();
        let mut all = targets(layout.frame, |x, y| layout.hit(x, y, 0.0));
        all.extend(targets(bar.rect, |x, y| Some((bar.hit(x, y)?, 0))));
        assert!(all.len() > 10);
        for ((id, part), rect) in all {
            // At this width only two tabs are in view, and one of them partly.
            let cut = matches!(id, Id::Tab(_) | Id::CloseTab(_)) && width < 400.0;
            assert!(
                cut || (rect.width >= 28.0 && rect.height >= 28.0),
                "{id:?} part {part} at {width}: {rect:?}"
            );
        }
    }
}

fn inside(inner: RectF, outer: RectF) -> bool {
    let slack = 0.01;
    inner.x >= outer.x - slack
        && inner.y >= outer.y - slack
        && inner.right() <= outer.right() + slack
        && inner.bottom() <= outer.bottom() + slack
}

#[test]
fn nothing_overlaps_at_any_size() {
    for (width, height) in SIZES {
        for (page, korean, count, search, about) in PAGES
            .into_iter()
            .flat_map(|page| [(page, true, 1, None, false), (page, false, 7, None, false)])
            .chain([VK_I, VK_X].map(|key| (Page::Theme, true, 1, Some(key), false)))
            .chain([true, false].map(|korean| (Page::Theme, korean, 1, None, true)))
        {
            let what = format!("{width}x{height} {page:?} {korean} {search:?} {about}");
            let mut app = App::open(page);
            app.keys(search.as_slice());
            if about {
                app.open_about();
            }
            app.ui.size = SizeF { width, height };
            app.state.korean = korean;
            app.tabs(count);
            app.state.settings.start_dir = Some(PathBuf::from("C:/work"));
            app.ui.hover = Some((Id::Theme(3), 0));
            app.ui.show_banner(Banner {
                text: "A rather long message that needs more than one line in a small window"
                    .into(),
                buttons: vec![
                    ("Start again".into(), BannerAction::RestartShell),
                    ("Later".into(), BannerAction::Dismiss),
                ],
                kind: BannerKind::Problem,
            });
            let model = app.state.model();
            let bar = app.bar();
            let grid = app.ui.grid_area(app.ui.size, &model);
            let below = RectF::new(0.0, bar.rect.height, width, height - bar.rect.height);

            assert!(inside(grid, below), "{what}");
            assert!(bar.strip.right() <= bar.new_tab.x, "{what}");
            assert!(bar.new_tab.right() <= bar.more.x, "{what}");
            let corner = width - model.window.caption_buttons.width;
            assert!(bar.more.right() <= corner, "{what}");
            for pair in bar.tabs.windows(2) {
                assert!(!pair[0].overlaps(pair[1]), "{what}");
            }

            let layout = app.ui.panel_layout(&model).unwrap();
            assert!(inside(layout.frame, below), "{what}");
            assert!(inside(layout.viewport, layout.frame), "{what}");
            assert!(layout.viewport.height >= 44.0, "{what}");
            let banner = app.ui.banner_layout(&model).unwrap();
            assert!(inside(banner.frame, below), "{what}");
            for button in &banner.buttons {
                assert!(inside(*button, banner.frame), "{what}");
            }
            assert!(!banner.buttons[0].overlaps(banner.buttons[1]), "{what}");
            let covers_all = layout.frame.width > width - 20.0;
            if !covers_all && layout.frame.x > 300.0 {
                assert!(!banner.frame.overlaps(layout.frame), "{what}");
            }

            for (fixed, items) in layout.groups() {
                for (index, item) in items.iter().enumerate() {
                    if fixed {
                        assert!(inside(item.rect, layout.frame), "{what}");
                        assert!(!item.rect.overlaps(layout.viewport), "{what}");
                    }
                    assert!(item.rect.x >= layout.frame.x, "{what}");
                    assert!(item.rect.right() <= layout.frame.right(), "{what}");
                    for other in &items[index + 1..] {
                        // Rows and the search may hold a button, and a text its link.
                        let nested = matches!(
                            other.id,
                            Some(
                                Id::RemoveTheme(_)
                                    | Id::ClearSearch
                                    | Id::ResetShortcut(_)
                                    | Id::ClearFolder
                                    | Id::Site
                            )
                        );
                        assert!(
                            nested || !item.rect.overlaps(other.rect),
                            "{what}: {:?} and {:?}",
                            item.id,
                            other.id
                        );
                    }
                }
            }
        }
    }
}

/// Repeats the same numbers on every run.
struct Random(u32);

impl Random {
    fn color(&mut self) -> Rgb {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        Rgb::hex(self.0 >> 8)
    }
}

#[test]
fn text_is_readable_in_any_theme() {
    let mut random = Random(7);
    let mut themes: Vec<Theme> = (0..200)
        .map(|_| {
            let mut theme = theme::dark();
            theme.background = random.color();
            theme.foreground = random.color();
            theme.palette = theme.palette.map(|_| random.color());
            theme
        })
        .collect();
    for gray in (0..=255).step_by(5) {
        let mut theme = theme::dark();
        let same = Rgb::new(gray, gray, gray);
        (theme.background, theme.foreground) = (same, same);
        theme.palette = [same; 16];
        themes.push(theme);
    }
    themes.extend([theme::dark(), theme::light()]);
    let app = App::new();
    let system = Colors::new(&UiModel {
        high_contrast: true,
        ..app.state.model()
    });
    for ink in [system.text, system.quiet] {
        assert!(ink.contrast(system.surface) >= READABLE);
    }
    for theme in &themes {
        let colors = Colors::new(&UiModel {
            theme,
            ..app.state.model()
        });
        let on_bar = [colors.bar, colors.bar_hover, colors.tab];
        let on_surface = [
            colors.surface,
            colors.control,
            colors.control_hover,
            colors.raised,
        ];
        let check = |name: &str, ink: Rgb, on: &[Rgb], least: f64| {
            for surface in on {
                let contrast = ink.contrast(*surface);
                assert!(
                    contrast >= least,
                    "{name} has {contrast:.2} on {surface:?} with background {:?} and text {:?}",
                    theme.background,
                    theme.foreground
                );
            }
        };
        check("title", colors.bar_text, &on_bar, READABLE);
        check("quiet title", colors.bar_quiet, &on_bar, READABLE);
        check("dot", colors.bar_accent, &on_bar, 3.0);
        check("text", colors.text, &on_surface, READABLE);
        check("quiet text", colors.quiet, &on_surface, READABLE);
        check("link", colors.link, &on_surface, READABLE);
        check("on accent", colors.on_accent, &[colors.accent], READABLE);
        let near = [colors.surface, colors.control];
        check("accent", colors.accent, &near, 3.0);
    }
}

#[test]
fn nothing_moves_when_motion_is_reduced() {
    let gfx = gfx();
    for reduce_motion in [true, false] {
        let mut app = App::new();
        app.state.reduce_motion = reduce_motion;
        let start = Instant::now();
        app.paint(&gfx, start);
        let steps: [fn(&mut App); 8] = [
            |app| {
                app.ui.open_panel(Page::Look);
            },
            |app| app.keys(&[VK_RETURN]),
            |app| app.keys(&[VK_ESCAPE]),
            |app| app.tabs(2),
            |app| app.keys(&[VK_TAB, VK_TAB, VK_TAB, VK_TAB, VK_TAB, VK_TAB, VK_SPACE]),
            |app| {
                app.pointer(PointerKind::Move, (30.0, 16.0));
            },
            |app| app.tabs(1),
            |app| {
                app.ui.close_panel();
            },
        ];
        for (index, step) in steps.into_iter().enumerate() {
            let now = start + Duration::from_secs(10 * (index as u64 + 1));
            step(&mut app);
            let moving = app.paint(&gfx, now);
            assert_eq!(moving, !reduce_motion, "step {index}");
            assert!(!app.paint(&gfx, now + millis(500)), "step {index}");
        }
    }
}

#[test]
fn an_animation_can_be_turned_around() {
    let gfx = gfx();
    let mut app = App::new();
    let start = Instant::now();
    app.paint(&gfx, start);
    let closed = gfx.pixels().unwrap();
    app.ui.open_panel(Page::Look);
    app.paint(&gfx, start);
    app.paint(&gfx, start + millis(60));
    let half = gfx.pixels().unwrap();
    app.ui.close_panel();
    // It starts from where it is, not from fully open.
    app.paint(&gfx, start + millis(60));
    assert!(gfx.pixels().unwrap() == half);
    app.paint(&gfx, start + millis(300));
    assert!(gfx.pixels().unwrap() == closed);
}

/// How far the panel is pushed from the page to its list, when the page is cut off on the left and
/// the list on the right. Looks at what is below the title.
fn pushed(
    frame: RectF,
    now: &ImagePixels,
    page: &ImagePixels,
    list: &ImagePixels,
) -> Option<usize> {
    let (left, right) = (frame.x as usize + 1, frame.right() as usize - 1);
    let (top, bottom) = (frame.y as usize + 48, frame.bottom() as usize - 12);
    let part = |image: &ImagePixels, y: usize, from: usize, to: usize| {
        let row = y * image.width as usize;
        image.rgba[(row + from) * 4..(row + to) * 4].to_vec()
    };
    // The edges of the panel, one pixel each, lie between the two.
    (1..right - left - 2).find(|by| {
        (top..bottom).all(|y| {
            part(now, y, left, right - by) == part(page, y, left + by, right)
                && part(now, y, right - by + 2, right) == part(list, y, left, left + by - 2)
        })
    })
}

#[test]
fn a_list_pushes_its_page_away_and_back() {
    let gfx = gfx();
    for (page, field) in [(Page::Look, Field::Font), (Page::Terminal, Field::Shell)] {
        let mut app = App::open(page);
        let mut now = Instant::now();
        app.paint(&gfx, now);
        now += millis(500);
        let mut shoot = |app: &mut App, after: u64| {
            now += millis(after);
            app.paint(&gfx, now);
            gfx.pixels().unwrap()
        };
        let on_page = shoot(&mut app, 0);
        let frame = app.ui.panel_layout(&app.state.model()).unwrap().frame;
        let choose = |app: &mut App, id: Id| {
            app.click_on(id);
            app.pointer(PointerKind::Leave, (0.0, 0.0));
        };

        app.state.reduce_motion = true;
        choose(&mut app, Id::Field(field));
        let in_list = shoot(&mut app, 0);
        choose(&mut app, Id::Back);
        assert!(shoot(&mut app, 0) == on_page);
        app.state.reduce_motion = false;

        choose(&mut app, Id::Field(field));
        assert!(shoot(&mut app, 0) == on_page);
        let early = pushed(frame, &shoot(&mut app, 30), &on_page, &in_list).unwrap();
        let late = pushed(frame, &shoot(&mut app, 30), &on_page, &in_list).unwrap();
        assert!(early < late);
        assert!(shoot(&mut app, 300) == in_list);

        choose(&mut app, Id::Back);
        assert!(shoot(&mut app, 0) == in_list);
        let early = pushed(frame, &shoot(&mut app, 30), &on_page, &in_list).unwrap();
        let late = pushed(frame, &shoot(&mut app, 30), &on_page, &in_list).unwrap();
        assert!(early > late);
        assert!(shoot(&mut app, 300) == on_page);
    }
}

#[test]
fn a_list_can_be_left_before_it_is_there() {
    let gfx = gfx();
    let mut app = App::open(Page::Look);
    let start = Instant::now();
    app.paint(&gfx, start);
    app.paint(&gfx, start + millis(500));
    let page = gfx.pixels().unwrap();
    app.click_on(Id::Field(Field::Font));
    app.pointer(PointerKind::Leave, (0.0, 0.0));
    app.paint(&gfx, start + millis(500));
    app.paint(&gfx, start + millis(560));
    let half = gfx.pixels().unwrap();
    assert!(half != page);
    app.click_on(Id::Back);
    app.pointer(PointerKind::Leave, (0.0, 0.0));
    app.paint(&gfx, start + millis(560));
    assert!(gfx.pixels().unwrap() == half);
    app.paint(&gfx, start + millis(800));
    assert!(gfx.pixels().unwrap() == page);
}

#[test]
fn the_information_about_moa_replaces_a_list_at_once() {
    let gfx = gfx();
    let start = Instant::now();
    let mut settled = App::open(Page::Look);
    settled.open_about();
    settled.paint(&gfx, start);
    settled.paint(&gfx, start + millis(500));
    let about = gfx.pixels().unwrap();

    let mut app = App::open(Page::Look);
    app.keys(&[VK_RETURN]);
    app.paint(&gfx, start);
    app.paint(&gfx, start + millis(500));
    app.open_about();
    app.ui.panel.ring = false;
    app.paint(&gfx, start + millis(500));
    assert!(gfx.pixels().unwrap() == about);
}
