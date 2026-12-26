//! The window, the loop, and everything that connects sessions, renderer, and interface.
//!
//! Windows calls the window procedure back from inside many of its functions. [`State`] never
//! calls such a function. It leaves an [`Effect`], which [`App`] carries out while nothing is
//! borrowed.

mod args;
pub mod clipboard;
mod dialogs;
mod drop;
mod ime;
mod input;
mod shells;
mod state;
mod system;
mod window;

pub use args::Args;
pub use dialogs::last_words;
pub use system::korean;

use crate::{
    keys::Action,
    model::{Frame, PixelRect},
    settings::Settings,
    ui::{DropHint, chord_text},
};
use dialogs::MenuItem;
use state::{Effect, State};
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    env, io,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::{Path, PathBuf},
    process::Command,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{HANDLE, HWND, POINT},
        Graphics::Gdi::ClientToScreen,
        System::{
            Diagnostics::Debug::MessageBeep,
            Ole::OleInitialize,
            Threading::{CreateEventW, CreateMutexExW, SYNCHRONIZATION_SYNCHRONIZE, SetEvent},
        },
        UI::{
            HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext},
            Shell::{SEE_MASK_FLAG_NO_UI, SHELLEXECUTEINFOW, ShellExecuteExW},
            WindowsAndMessaging::{
                DestroyWindow, DispatchMessageW, FLASHW_TIMERNOFG, FLASHW_TRAY, FLASHWINFO,
                FlashWindowEx, GetQueueStatus, IDCANCEL, IDOK, MB_OK, MESSAGEBOX_RESULT, MSG,
                MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, PEEK_MESSAGE_REMOVE_TYPE,
                PM_QS_POSTMESSAGE, PM_REMOVE, PeekMessageW, QS_ALLINPUT, QS_POSTMESSAGE,
                SHOW_WINDOW_CMD, SW_SHOWNORMAL, TranslateMessage, WINDOWPLACEMENT, WM_KEYDOWN,
                WM_QUIT, WM_SYSKEYDOWN,
            },
        },
    },
    core::{HSTRING, PCWSTR, w},
};

const THEME_SITE: &str = "https://iterm2colorschemes.com";
const REPOSITORY: &str = "https://github.com/Potato-Y/moa";
/// Next to moa.exe.
const LICENSES: &str = "THIRD-PARTY-NOTICES.txt";

/// One window. Lives on the thread that made it.
pub struct App {
    window: HWND,
    wake: Arc<OwnedHandle>,
    state: RefCell<State>,
    /// Posted messages that were taken from the queue before their turn.
    later: RefCell<VecDeque<MSG>>,
    config_dir: PathBuf,
    /// Where to go back to from full screen.
    before_full_screen: Cell<Option<WINDOWPLACEMENT>>,
    input_method_off: Cell<bool>,
    /// Where the candidate window was last told to stay clear of.
    candidates: Cell<Option<PixelRect>>,
}

/// Runs one window until it closes.
pub fn run(args: Args) -> io::Result<()> {
    hold_name(w!("moa-is-running"));
    let app = App::open(args, window::start_mode())?;
    while app.step(None) {}
    Ok(())
}

/// The installer looks for this name, so that it never closes a moa in use. Windows takes the mutex
/// away when moa ends.
fn hold_name(name: windows::core::PCWSTR) {
    // A moa that runs as administrator lets this one wait for its mutex and nothing more.
    let _ = unsafe { CreateMutexExW(None, name, 0, SYNCHRONIZATION_SYNCHRONIZE.0) };
}

impl App {
    /// Opens the window with its first tab.
    pub fn open(args: Args, show: SHOW_WINDOW_CMD) -> io::Result<Rc<Self>> {
        unsafe {
            // The manifest of moa.exe says the same. Programs without it can open windows too.
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            OleInitialize(None)?;
        }
        system::follow_dark_menus();
        let config_dir = args.config_dir.unwrap_or_else(|| {
            let roaming = env::var_os("APPDATA").unwrap_or_default();
            Path::new(&roaming).join("moa")
        });
        let settings = Settings::load(&config_dir);
        let placement = settings.window.filter(|_| settings.restore_window);
        let window = window::create(placement)?;

        let wake = unsafe { CreateEventW(None, false, false, None)? };
        let wake = Arc::new(unsafe { OwnedHandle::from_raw_handle(wake.0) });
        let signal = {
            let wake = wake.clone();
            Arc::new(move || {
                let _ = unsafe { SetEvent(HANDLE(wake.as_raw_handle())) };
            })
        };
        let scale = window::scale(window);
        let state = State::new(window, scale, config_dir.clone(), settings, signal)?;
        let app = Rc::new(Self {
            window,
            wake,
            state: RefCell::new(state),
            later: RefCell::default(),
            config_dir,
            before_full_screen: Cell::new(None),
            input_method_off: Cell::new(false),
            candidates: Cell::new(None),
        });
        window::attach(&app)?;
        {
            let mut state = app.state.borrow_mut();
            state.layout();
            state.open_tab(args.command, args.dir)?;
            state.warn_about_console();
        }
        app.settle();
        app.state.borrow_mut().draw();
        window::show(
            window,
            show,
            placement.is_some_and(|placement| placement.maximized),
        );
        Ok(app)
    }

    pub fn window(&self) -> HWND {
        self.window
    }

    /// Handles everything there is to do, then sleeps until there is more or `limit` is over.
    /// False once the window is gone.
    pub fn step(&self, limit: Option<Duration>) -> bool {
        while let Some(message) = self.next_message() {
            if message.message == WM_QUIT {
                return false;
            }
            if message.message == WM_KEYDOWN || message.message == WM_SYSKEYDOWN {
                // The character of a key lines up behind everything posted before it. With that out
                // of the way, the key finds its own character and nobody else's.
                while let Some(message) = posted() {
                    self.later.borrow_mut().push_back(message);
                }
            }
            unsafe {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        let sleep = [self.tick(), limit].into_iter().flatten().min();
        // Rounded up, because waking too early only means going to sleep again.
        let sleep = sleep.map_or(u32::MAX, |sleep| sleep.as_micros().div_ceil(1000) as u32);
        if sleep > 0 && self.later.borrow().is_empty() {
            let wake = HANDLE(self.wake.as_raw_handle());
            unsafe {
                MsgWaitForMultipleObjectsEx(Some(&[wake]), sleep, QS_ALLINPUT, MWMO_INPUTAVAILABLE)
            };
        }
        true
    }

    fn next_message(&self) -> Option<MSG> {
        let later = self.later.borrow_mut().pop_front();
        later.or_else(|| peek(PM_REMOVE))
    }

    /// One round of output, clock, and at most one frame. Returns how long to sleep after it.
    fn tick(&self) -> Option<Duration> {
        {
            let mut state = self.state.borrow_mut();
            state.pump();
            state.follow_clock();
        }
        self.settle();
        let visible = !self.state.borrow().wants_drawing() || window::is_visible(self.window);
        if visible && self.state.borrow().wants_drawing() {
            self.state.borrow_mut().draw();
            if self.state.borrow().composition.is_some() {
                self.move_candidates();
            }
        }
        self.state.borrow().sleep(visible)
    }

    /// Carries out what the last change to the state called for.
    fn settle(&self) {
        loop {
            // Not in the loop condition, which would keep the state borrowed.
            let effect = self.state.borrow_mut().effects.pop_front();
            let Some(effect) = effect else { break };
            self.carry_out(effect);
        }
        self.follow_panel();
    }

    fn carry_out(&self, effect: Effect) {
        let strings = self.state.borrow().scene.strings();
        match effect {
            Effect::Frame => self.update_frame(),
            Effect::Copy(text) => {
                if clipboard::write(self.window, &text).is_err() {
                    self.state.borrow_mut().clipboard_problem();
                }
            }
            Effect::Paste { tab } => match clipboard::read(self.window) {
                Ok(Some(text)) => self.state.borrow_mut().paste(tab, text, false),
                Ok(None) => {}
                Err(_) => self.state.borrow_mut().clipboard_problem(),
            },
            Effect::ConfirmPaste { tab, text } => {
                let detail = format!("{}\n\n{}", strings.ask_paste_detail, preview(&text));
                let accept = self.ask(strings.ask_paste, &detail, strings.right_click_paste, IDOK);
                if accept {
                    self.state.borrow_mut().paste(tab, text, true);
                }
            }
            Effect::TerminalMenu => self.terminal_menu(),
            Effect::MainMenu { x, y } => self.main_menu((x, y)),
            Effect::ImportThemes => {
                let _ticking = self.keep_ticking();
                let files = dialogs::pick_files(self.window, strings.themes_file_dialog);
                if !files.is_empty() {
                    self.state.borrow_mut().import_themes(&files);
                }
            }
            Effect::PickStartFolder => {
                let _ticking = self.keep_ticking();
                let folder = dialogs::pick_folder(self.window, strings.folder_dialog);
                if folder.is_some() {
                    let mut state = self.state.borrow_mut();
                    let settings = Settings {
                        start_dir: folder,
                        ..state.scene.settings.clone()
                    };
                    state.change(settings);
                }
            }
            Effect::OpenThemeSite => self.open_outside(THEME_SITE),
            Effect::CopyVersion => {
                let copied =
                    clipboard::write(self.window, concat!("moa ", env!("CARGO_PKG_VERSION")));
                let mut state = self.state.borrow_mut();
                match copied {
                    Ok(()) => state.notice(strings.version_copied.into()),
                    Err(_) => state.clipboard_problem(),
                }
            }
            Effect::OpenRepository => self.open_outside(REPOSITORY),
            Effect::OpenLicenses => match env::current_exe() {
                Ok(program) => self.open_outside(program.with_file_name(LICENSES)),
                Err(error) => self.state.borrow_mut().problem(error.to_string()),
            },
            Effect::NewWindow => {
                let started = env::current_exe().and_then(|program| {
                    let mut command = Command::new(program);
                    command.arg("--config-dir").arg(&self.config_dir).spawn()
                });
                if let Err(error) = started {
                    self.state.borrow_mut().problem(error.to_string());
                }
            }
            Effect::FullScreen => self.toggle_full_screen(),
            Effect::CloseTab { tab, ask } => self.close_tab(tab, ask),
            Effect::Beep => {
                let _ = unsafe { MessageBeep(MB_OK) };
            }
            Effect::Attention => {
                let flash = FLASHWINFO {
                    cbSize: size_of::<FLASHWINFO>() as u32,
                    hwnd: self.window,
                    dwFlags: FLASHW_TRAY | FLASHW_TIMERNOFG,
                    uCount: 1,
                    dwTimeout: 0,
                };
                let _ = unsafe { FlashWindowEx(&flash) };
            }
            Effect::Update(release) => self.open_outside(release.page()),
        }
    }

    /// Opens a site or a file in the program that people chose for it.
    fn open_outside(&self, target: impl AsRef<Path>) {
        let target = target.as_ref();
        let file = HSTRING::from(target);
        let mut call = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_FLAG_NO_UI,
            hwnd: self.window,
            lpVerb: w!("open"),
            lpFile: PCWSTR(file.as_ptr()),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        if let Err(error) = unsafe { ShellExecuteExW(&mut call) } {
            let mut state = self.state.borrow_mut();
            let text = state.scene.strings().open_failed;
            let text = text.replace("{}", &target.display().to_string());
            state.problem(format!("{text} {error}"));
        }
    }

    /// Runs an action the way its shortcut does.
    pub fn run(&self, action: Action) {
        self.finish_composition();
        self.state.borrow_mut().act(action);
        self.settle();
    }

    pub fn drop_files(&self, files: &[PathBuf], purpose: DropHint) {
        self.finish_composition();
        {
            let mut state = self.state.borrow_mut();
            match (purpose, state.active_id()) {
                (DropHint::ImportTheme, _) => state.import_themes(files),
                (DropHint::PastePath, Some(tab)) => {
                    state.paste(tab, clipboard::quoted(files), false);
                }
                (DropHint::PastePath, None) => {}
            }
        }
        self.settle();
    }

    fn ask(&self, question: &str, detail: &str, accept: &str, default: MESSAGEBOX_RESULT) -> bool {
        let cancel = self.state.borrow().scene.strings().cancel;
        let _ticking = self.keep_ticking();
        dialogs::confirm(self.window, question, detail, accept, cancel, default)
    }

    /// Enter cancels, because closing ends what runs.
    fn ask_to_close(&self, question: &str) -> bool {
        let strings = self.state.borrow().scene.strings();
        self.ask(question, strings.ask_close_detail, strings.close, IDCANCEL)
    }

    fn close_tab(&self, id: u64, ask: bool) {
        let last = || self.state.borrow().tabs.len() == 1;
        let busy = {
            let mut state = self.state.borrow_mut();
            let asks = ask && state.scene.settings.confirm_close;
            let Some(tab) = state.tab(id) else { return };
            asks && tab.session.has_running_program()
        };
        if busy {
            let strings = self.state.borrow().scene.strings();
            let question = if last() {
                strings.ask_close_window
            } else {
                strings.ask_close_tab
            };
            if !self.ask_to_close(question) {
                return;
            }
        }
        // Any tab may have ended while the question was open.
        if self.state.borrow_mut().tab(id).is_none() {
            return;
        }
        if self.state.borrow().is_active(id) {
            self.finish_composition();
        }
        if last() {
            let _ = unsafe { DestroyWindow(self.window) };
        } else {
            self.state.borrow_mut().remove_tab(id);
        }
    }

    fn close_window(&self) {
        let busy = {
            let state = self.state.borrow();
            state.scene.settings.confirm_close
                && state
                    .tabs
                    .iter()
                    .any(|tab| tab.session.has_running_program())
        };
        if busy {
            let strings = self.state.borrow().scene.strings();
            if !self.ask_to_close(strings.ask_close_window) {
                return;
            }
        }
        self.finish_composition();
        let _ = unsafe { DestroyWindow(self.window) };
    }

    fn terminal_menu(&self) {
        let (selected, at) = {
            let mut state = self.state.borrow_mut();
            let tab = state.active_tab();
            let selected = tab.is_some_and(|tab| tab.session.selection_text().is_some());
            (selected, state.pointer.at)
        };
        let mut at = POINT {
            x: at.0 as i32,
            y: at.1 as i32,
        };
        let _ = unsafe { ClientToScreen(self.window, &mut at) };
        let items = [
            self.item(Action::Copy, selected),
            self.item(Action::Paste, clipboard::has_text()),
            self.item(Action::SelectAll, true),
            MenuItem::Separator,
            self.item(Action::Settings, true),
        ];
        if let Some(action) = dialogs::menu(self.window, (at.x, at.y), false, &items) {
            self.state.borrow_mut().act(action);
        }
    }

    fn main_menu(&self, corner: (f32, f32)) {
        #[derive(Clone, Copy)]
        enum Choice {
            Run(Action),
            Shell(usize),
            About,
        }
        let run = |action| match self.item(action, true) {
            MenuItem::Choice {
                label, shortcut, ..
            } => MenuItem::Choice {
                value: Choice::Run(action),
                label,
                shortcut,
                enabled: true,
            },
            MenuItem::Separator => MenuItem::Separator,
        };
        let mut items = vec![
            run(Action::NewTab),
            run(Action::NewWindow),
            MenuItem::Separator,
        ];
        let scale = {
            let state = self.state.borrow();
            let shells = state.scene.shells.iter().enumerate();
            items.extend(shells.map(|(index, shell)| MenuItem::Choice {
                value: Choice::Shell(index),
                label: shell.label.clone(),
                shortcut: String::new(),
                enabled: true,
            }));
            state.scale
        };
        items.extend([
            MenuItem::Separator,
            run(Action::FullScreen),
            run(Action::Settings),
            MenuItem::Separator,
            MenuItem::Choice {
                value: Choice::About,
                label: self.state.borrow().scene.strings().about.into(),
                shortcut: String::new(),
                enabled: true,
            },
        ]);
        let mut at = POINT {
            x: (corner.0 * scale) as i32,
            y: (corner.1 * scale) as i32,
        };
        let _ = unsafe { ClientToScreen(self.window, &mut at) };
        let choice = dialogs::menu(self.window, (at.x, at.y), true, &items);
        let mut state = self.state.borrow_mut();
        match choice {
            Some(Choice::Run(action)) => {
                state.act(action);
            }
            Some(Choice::Shell(index)) => {
                let command = state.scene.shells[index].command.clone();
                state.new_tab(Some(command));
            }
            Some(Choice::About) => state.open_about(),
            None => {}
        }
    }

    fn item(&self, action: Action, enabled: bool) -> MenuItem<Action> {
        let state = self.state.borrow();
        let strings = state.scene.strings();
        let chord = state.scene.settings.keys.chord(action);
        let info = action.info();
        let label = match action {
            Action::Settings => strings.settings_menu,
            _ if state.scene.system.korean => info.korean,
            _ => info.english,
        };
        MenuItem::Choice {
            value: action,
            label: label.into(),
            shortcut: chord.map_or_else(String::new, |chord| chord_text(Some(chord), strings)),
            enabled,
        }
    }
}

/// What tests and measurements look at.
impl App {
    /// The shown terminal as of the last drawing.
    pub fn frame(&self) -> Option<Frame> {
        let mut state = self.state.borrow_mut();
        state
            .active_tab()
            .map(|tab| tab.session.last_frame().clone())
    }

    /// The text drawn for the input method, and where in the client area.
    pub fn composition(&self) -> Option<(String, PixelRect)> {
        let mut state = self.state.borrow_mut();
        let preedit = state.composition.as_ref()?.preedit()?;
        Some((preedit.text, state.composition_area()?))
    }

    /// Top left of the grid in the client area, and the size of a cell, in pixels.
    pub fn grid(&self) -> ((f32, f32), (u32, u32)) {
        let state = self.state.borrow();
        (state.origin, state.cell_size())
    }

    /// When the latest frame was handed to the display.
    pub fn presented(&self) -> Instant {
        self.state.borrow().presented
    }
}

fn peek(options: PEEK_MESSAGE_REMOVE_TYPE) -> Option<MSG> {
    let mut message = MSG::default();
    let found = unsafe { PeekMessageW(&mut message, None, 0, 0, options) };
    found.as_bool().then_some(message)
}

/// The next posted message, or `None` when there is none. `PeekMessageW` also finds nothing when
/// it has just delivered a message that another thread sent, so the status has to agree.
fn posted() -> Option<MSG> {
    // The status alone may promise a message that never comes.
    for _ in 0..1000 {
        let message = peek(PM_REMOVE | PM_QS_POSTMESSAGE);
        if message.is_some() || unsafe { GetQueueStatus(QS_POSTMESSAGE) } >> 16 == 0 {
            return message;
        }
    }
    None
}

/// The beginning of a text, for a dialog.
fn preview(text: &str) -> String {
    const LINES: usize = 6;
    const CHARS: usize = 80;
    let mut lines: Vec<String> = text
        .lines()
        .take(LINES)
        .map(|line| {
            let line = line.replace(char::is_control, " ");
            match line.char_indices().nth(CHARS) {
                Some((end, _)) => format!("{}…", &line[..end]),
                None => line,
            }
        })
        .collect();
    if text.lines().nth(LINES).is_some() {
        lines.push("…".into());
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        keys::Chord,
        model::{KeyAction, KeyInput, Mods, MouseButton},
        settings::Bell,
        theme,
        ui::{BannerAction, BannerKind, Page, Response, UiAction},
        update::{self, Release, Status},
    };
    use std::{
        fs, iter, mem, slice,
        sync::{
            Mutex,
            mpsc::{Sender, channel},
        },
        thread,
    };
    use windows::{
        Win32::{
            Foundation::{CloseHandle, GENERIC_ALL, LPARAM, POINT, RECT, WPARAM},
            Graphics::{
                Dwm::{DWMWA_CAPTION_BUTTON_BOUNDS, DwmGetWindowAttribute},
                Gdi::*,
            },
            Security::{
                Authorization::{
                    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
                },
                PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES,
            },
            System::{
                StationsAndDesktops::*,
                Threading::{CreateMutexW, OpenMutexW},
            },
            UI::{
                Input::KeyboardAndMouse::{VIRTUAL_KEY, VK_ESCAPE, VK_OEM_COMMA, VK_RETURN, VK_UP},
                WindowsAndMessaging::*,
            },
        },
        core::w,
    };

    fn open(name: &str) -> (Rc<App>, PathBuf) {
        open_with(name, "cmd.exe /k prompt $G")
    }

    fn open_with(name: &str, command: &str) -> (Rc<App>, PathBuf) {
        open_set(name, command, "")
    }

    fn open_set(name: &str, command: &str, config: &str) -> (Rc<App>, PathBuf) {
        let folder = env::temp_dir().join(format!("moa-{name}-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("config"), config).unwrap();
        let args = Args {
            config_dir: Some(folder.clone()),
            dir: None,
            command: Some(command.into()),
        };
        (App::open(args, SW_SHOWNOACTIVATE).unwrap(), folder)
    }

    fn close(app: &App, folder: PathBuf) {
        unsafe { DestroyWindow(app.window()) }.unwrap();
        while app.step(None) {}
        fs::remove_dir_all(folder).unwrap();
    }

    /// The window and its client area on the screen.
    fn areas(app: &App) -> (RECT, RECT) {
        let (mut window, mut client, mut corner) =
            (RECT::default(), RECT::default(), POINT::default());
        unsafe {
            GetWindowRect(app.window(), &mut window).unwrap();
            GetClientRect(app.window(), &mut client).unwrap();
            let _ = ClientToScreen(app.window(), &mut corner);
        }
        client.left += corner.x;
        client.right += corner.x;
        client.top += corner.y;
        client.bottom += corner.y;
        (window, client)
    }

    fn step_until(app: &App, what: &str, done: impl Fn() -> bool) {
        let started = Instant::now();
        while !done() {
            assert!(
                started.elapsed() < Duration::from_secs(20),
                "waited for {what}"
            );
            assert!(app.step(Some(Duration::from_millis(10))));
        }
    }

    #[test]
    fn the_window_draws_and_goes_on_with_a_new_device() {
        let (app, folder) = open("device");
        let prompt = || {
            let lines = app.frame().unwrap().lines;
            lines
                .iter()
                .any(|line| line.cells[0].text == crate::model::CellText::Char('>'))
        };
        step_until(&app, "the prompt", prompt);

        let (window, client) = areas(&app);
        assert_eq!(client.top, window.top, "the bar replaces the title bar");

        let (before, grid) = (app.presented(), app.grid());
        app.state.borrow_mut().lose_graphics();
        step_until(&app, "a frame", || app.presented() > before);
        assert_eq!(app.grid(), grid);
        assert!(prompt());

        close(&app, folder);
    }

    #[test]
    fn a_restart_needs_a_program_that_ended() {
        let (app, folder) = open("restart");
        let id = || app.state.borrow().tabs[0].id;
        let running = id();
        app.state.borrow_mut().restart_tab();
        assert_eq!(id(), running);

        app.state.borrow_mut().text("exit 3\r");
        step_until(&app, "the end", || {
            app.state.borrow().tabs[0].exit_code == Some(3)
        });
        app.state.borrow_mut().restart_tab();
        assert_ne!(id(), running);
        close(&app, folder);
    }

    /// Makes this thread work where nobody else does, for windows that take the focus.
    fn leave_the_desktop() -> HDESK {
        // Windows denies access to a desktop that another test is just making.
        static TURN: Mutex<()> = Mutex::new(());
        let _turn = TURN.lock().unwrap();
        unsafe {
            let name = w!("moa-test");
            let access = GENERIC_ALL.0;
            let desktop =
                CreateDesktopW(name, None, None, Default::default(), access, None).unwrap();
            SetThreadDesktop(desktop).unwrap();
            desktop
        }
    }

    #[test]
    fn the_window_closes_with_its_last_tab() {
        let desktop = leave_the_desktop().0 as usize;
        let (app, folder) = open_with("last", "cmd.exe /k ping -n 60 127.0.0.1 >nul");
        step_until(&app, "a running program", || {
            app.state.borrow().tabs[0].session.has_running_program()
        });
        let id = app.state.borrow().tabs[0].id;
        // Its end is only noticed once the question is open.
        app.state
            .borrow_mut()
            .new_tab(Some("cmd.exe /c exit".into()));
        let answer = thread::spawn(move || unsafe {
            SetThreadDesktop(HDESK(desktop as _)).unwrap();
            let started = Instant::now();
            let question = loop {
                if let Ok(window) = FindWindowW(w!("#32770"), w!("moa")) {
                    break window;
                }
                assert!(started.elapsed() < Duration::from_secs(20));
                thread::sleep(Duration::from_millis(50));
            };
            // Windows may prepare its input method for seconds before the question reads messages.
            SendMessageW(question, WM_NULL, None, None);
            thread::sleep(Duration::from_secs(2));
            let accept = WPARAM(IDOK.0 as usize);
            PostMessageW(Some(question), WM_COMMAND, accept, LPARAM(0)).unwrap();
        });
        app.close_tab(id, true);
        answer.join().unwrap();
        assert!(!unsafe { IsWindow(Some(app.window())) }.as_bool());
        while app.step(None) {}
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_minimized_window_is_remembered_as_maximized() {
        leave_the_desktop();
        let (app, folder) = open("minimized");
        for mode in [SW_MAXIMIZE, SW_MINIMIZE] {
            let _ = unsafe { ShowWindow(app.window(), mode) };
        }
        unsafe { DestroyWindow(app.window()) }.unwrap();
        while app.step(None) {}
        assert!(Settings::load(&folder).window.unwrap().maximized);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn every_size_uses_the_whole_window() {
        // Maximizing activates a window.
        leave_the_desktop();
        let (app, folder) = open("sizes");
        let screen = unsafe {
            let monitor = MonitorFromWindow(app.window(), MONITOR_DEFAULTTOPRIMARY);
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            assert!(GetMonitorInfoW(monitor, &mut info).as_bool());
            info
        };
        let before = areas(&app);
        let bar = || app.state.borrow().bar_height();
        let (normal, cell) = (bar(), app.grid().1);

        let _ = unsafe { ShowWindow(app.window(), SW_MAXIMIZE) };
        let ((window, mut client), work) = (areas(&app), screen.rcWork);
        // The part above the screen belongs to the title bar, which looks no taller.
        assert_eq!(client.top, window.top);
        assert_eq!(client.top + bar(), work.top + normal);
        client.top = work.top;
        assert_eq!(client, work);
        let padding = app.state.borrow().scene.settings.padding as i32;
        let room = work.bottom - work.top - normal - 2 * padding;
        assert_eq!(i32::from(app.frame().unwrap().rows), room / cell.1 as i32);
        let _ = unsafe { ShowWindow(app.window(), SW_RESTORE) };
        assert_eq!(areas(&app), before);
        assert_eq!(bar(), normal);

        app.run(Action::FullScreen);
        assert_eq!(areas(&app), (screen.rcMonitor, screen.rcMonitor));
        app.run(Action::FullScreen);
        assert_eq!(areas(&app), before);

        // A move to a screen at 150 %.
        let area = RECT {
            left: 50,
            top: 50,
            right: 950,
            bottom: 650,
        };
        let (dpi, at) = (WPARAM(144 << 16 | 144), LPARAM(&raw const area as isize));
        unsafe { SendMessageW(app.window(), WM_DPICHANGED, Some(dpi), Some(at)) };
        assert_eq!(areas(&app).0, area);
        assert_eq!(bar(), normal * 3 / 2);
        assert!(app.grid().1.1 * 10 >= cell.1 * 14);

        // And back while maximized. The size stays, so no WM_SIZE follows.
        let _ = unsafe { ShowWindow(app.window(), SW_MAXIMIZE) };
        let (window, client) = areas(&app);
        assert_eq!(client.top + bar(), work.top + normal * 3 / 2);
        let (dpi, at) = (WPARAM(96 << 16 | 96), LPARAM(&raw const window as isize));
        unsafe { SendMessageW(app.window(), WM_DPICHANGED, Some(dpi), Some(at)) };
        assert_eq!(areas(&app), (window, client));
        assert_eq!(client.top + bar(), work.top + normal);
        app.run(Action::FullScreen);
        assert_eq!(bar(), 0);
        close(&app, folder);
    }

    #[test]
    fn the_caption_buttons_work_at_every_size() {
        // Maximizing activates a window.
        leave_the_desktop();
        let (app, folder) = open("buttons");
        // What Windows finds in the middle of each button.
        let hits = || {
            let (window, mut buttons) = (areas(&app).0, RECT::default());
            let (out, size) = (&raw mut buttons, size_of::<RECT>() as u32);
            let which = DWMWA_CAPTION_BUTTON_BOUNDS;
            unsafe { DwmGetWindowAttribute(app.window(), which, out.cast(), size) }.unwrap();
            let y = window.top + (buttons.top + buttons.bottom) / 2;
            [1, 3, 5].map(|sixth| {
                let x = window.left + buttons.left + (buttons.right - buttons.left) * sixth / 6;
                let at = LPARAM((y << 16 | x & 0xffff) as isize);
                unsafe { SendMessageW(app.window(), WM_NCHITTEST, None, Some(at)) }.0 as u32
            })
        };
        let buttons = [HTMINBUTTON, HTMAXBUTTON, HTCLOSE];
        assert_eq!(hits(), buttons, "normal");
        let _ = unsafe { ShowWindow(app.window(), SW_MAXIMIZE) };
        assert_eq!(hits(), buttons, "maximized");
        app.run(Action::FullScreen);
        app.run(Action::FullScreen);
        assert_eq!(hits(), buttons, "maximized after full screen");
        let _ = unsafe { ShowWindow(app.window(), SW_RESTORE) };
        assert_eq!(hits(), buttons, "restored");
        close(&app, folder);
    }

    #[test]
    fn moa_holds_its_name_next_to_an_elevated_moa() {
        let name = w!("moa-test-is-running");
        let elevated = unsafe {
            // Others may only read it and wait for it, as with what an elevated program makes.
            let access = w!("D:(A;;GXGR;;;WD)");
            let mut descriptor = PSECURITY_DESCRIPTOR::default();
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                access,
                SDDL_REVISION_1,
                &mut descriptor,
                None,
            )
            .unwrap();
            let attributes = SECURITY_ATTRIBUTES {
                nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: descriptor.0,
                bInheritHandle: false.into(),
            };
            CreateMutexW(Some(&attributes), false, name).unwrap()
        };
        hold_name(name);
        unsafe { CloseHandle(elevated) }.unwrap();
        let known = unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, name) };
        assert!(known.is_ok(), "the name went away with the elevated moa");
    }

    fn ask(app: &App, action: UiAction) {
        app.state.borrow_mut().respond(Response {
            actions: vec![action],
            ..Default::default()
        });
        app.settle();
    }

    const UNDO: UiAction = UiAction::Banner(BannerAction::Undo);

    fn change(app: &App, edit: impl FnOnce(&mut Settings)) {
        let mut settings = app.state.borrow().scene.settings.clone();
        edit(&mut settings);
        ask(app, UiAction::Change(settings));
    }

    fn offers_undo(app: &App) -> bool {
        app.state.borrow().ui.offers(BannerAction::Undo)
    }

    /// Writes more lines to every tab than the default history holds.
    fn fill(app: &App) {
        for tab in &mut app.state.borrow_mut().tabs {
            tab.session.write("line\r\n".repeat(14_000).as_bytes());
        }
    }

    /// Which tabs still have every line from `fill`.
    fn full(app: &App) -> Vec<bool> {
        let state = app.state.borrow();
        let totals = state.tabs.iter().map(|tab| tab.session.scrollbar().total);
        totals.map(|total| total >= 14_000).collect()
    }

    const PROMPT: &str = "cmd.exe /k prompt $G";

    type Way = fn(&App);

    #[test]
    fn undo_of_a_reset_brings_the_history_back() {
        let (app, folder) = open_set("history", PROMPT, "scrollback_lines = 50000");
        let lines = || app.state.borrow().scene.settings.scrollback_lines;
        fill(&app);
        ask(&app, UiAction::ResetPage(Page::Terminal));
        assert_eq!(lines(), 10_000);
        app.state.borrow_mut().new_tab(Some(PROMPT.into()));
        fill(&app);
        ask(&app, UNDO);
        assert_eq!(lines(), 50_000);
        assert_eq!(full(&app), [true, true]);

        // Next to an undo for another page, a shorter history does not wait.
        change(&app, |settings| settings.font_size = 20.0);
        ask(&app, UiAction::ResetPage(Page::Look));
        change(&app, |settings| settings.scrollback_lines = 10_000);
        assert!(offers_undo(&app));
        assert_eq!(full(&app), [false, false]);
        close(&app, folder);
    }

    #[test]
    fn the_history_gets_short_once_no_undo_needs_it() {
        let ways: [Way; 4] = [
            |app| change(app, |settings| settings.bell = Bell::Off),
            |app| ask(app, UiAction::ResetPage(Page::Look)),
            |app| {
                app.state.borrow_mut().problem("Something else".into());
                app.step(Some(Duration::ZERO));
            },
            |app| {
                // Without motion no other frame follows the last one of the banner.
                app.state.borrow_mut().scene.system.reduce_motion = true;
                let started = Instant::now();
                while offers_undo(app) {
                    app.step(Some(Duration::from_secs(20)));
                }
                assert!(started.elapsed() < Duration::from_secs(12), "it slept");
                app.step(Some(Duration::ZERO));
            },
        ];
        // Under another window nothing would be drawn, and the banner would stay.
        leave_the_desktop();
        for (index, way) in ways.into_iter().enumerate() {
            let config = "scrollback_lines = 50000\nfont_size = 20";
            let (app, folder) = open_set("short", PROMPT, config);
            ask(&app, UiAction::ResetPage(Page::Terminal));
            app.state.borrow_mut().new_tab(Some(PROMPT.into()));
            fill(&app);
            assert_eq!(full(&app), [true, true], "way {index}");
            way(&app);
            assert_eq!(full(&app), [false, false], "way {index}");
            app.state.borrow_mut().new_tab(Some(PROMPT.into()));
            fill(&app);
            assert_eq!(full(&app), [false; 3], "way {index}");
            close(&app, folder);
        }
    }

    #[test]
    fn undo_never_takes_back_a_later_change() {
        let zoom: Way = |app| app.run(Action::FontLarger);
        let ways: [(Page, Way); 4] = [
            (Page::Look, |app| change(app, |it| it.opacity = 0.8)),
            (Page::Look, zoom),
            (Page::Terminal, |app| change(app, |it| it.bell = Bell::Off)),
            (Page::Shortcuts, |app| {
                change(app, |it| {
                    it.keys.set(Action::FullScreen, Chord::parse("f9"));
                });
            }),
        ];
        let config = "font_size = 20\nscrollback_lines = 50000\nkey.new_tab = ctrl+shift+n";
        for (index, (page, way)) in ways.into_iter().enumerate() {
            let (app, folder) = open_set("later", PROMPT, config);
            let settings = || app.state.borrow().scene.settings.clone();
            ask(&app, UiAction::ResetPage(page));
            assert!(offers_undo(&app), "way {index}");
            way(&app);
            let changed = settings();
            ask(&app, UNDO);
            assert_eq!(settings(), changed, "way {index}");
            assert!(!offers_undo(&app), "way {index}");
            close(&app, folder);
        }

        // Another page has nothing to do with it.
        let (app, folder) = open_set("later", PROMPT, config);
        let before = app.state.borrow().scene.settings.clone();
        ask(&app, UiAction::ResetPage(Page::Terminal));
        zoom(&app);
        assert!(offers_undo(&app));
        ask(&app, UNDO);
        let expected = Settings {
            font_size: 21.0,
            ..before
        };
        assert_eq!(app.state.borrow().scene.settings, expected);
        close(&app, folder);
    }

    #[test]
    fn undo_of_an_import_leaves_a_theme_chosen_later() {
        let (app, folder) = open("import");
        let file = folder.join("Mine.conf");
        let palette: String = (0..16)
            .map(|i| format!("palette = {i}=#808080\n"))
            .collect();
        let text = palette + "background = #101820\nforeground = #e0e0e0\n";
        fs::write(&file, text).unwrap();
        let theme = || app.state.borrow().scene.settings.theme.clone();
        let import = || {
            app.state.borrow_mut().import_themes(slice::from_ref(&file));
        };
        import();
        assert_eq!(theme(), "Mine");
        ask(&app, UNDO);
        assert_eq!(theme(), theme::DARK);

        import();
        change(&app, |settings| settings.theme = theme::LIGHT.into());
        ask(&app, UNDO);
        assert_eq!(theme(), theme::LIGHT);
        assert!(!offers_undo(&app));
        close(&app, folder);
    }

    /// Chooses an entry of the main menu, counted from its end.
    fn choose(app: &App, from_end: usize) {
        // The menu takes these from the queue. Up goes to its end.
        for key in iter::repeat_n(VK_UP, from_end).chain([VK_RETURN]) {
            let key = WPARAM(key.0.into());
            unsafe { PostMessageW(Some(app.window()), WM_KEYDOWN, key, LPARAM(0)) }.unwrap();
        }
        app.main_menu((900.0, 32.0));
    }

    fn press(app: &App, mods: u16, key: VIRTUAL_KEY) {
        let input = KeyInput {
            action: KeyAction::Press,
            virtual_key: key.0,
            scan_code: 0,
            extended: false,
            mods: Mods(mods),
            text: String::new(),
        };
        app.state.borrow_mut().key(&input, false);
    }

    fn title(app: &App) -> Option<&'static str> {
        let state = app.state.borrow();
        state.ui.panel_title(&state.scene.model())
    }

    #[test]
    fn the_last_entry_of_the_menu_opens_the_information_about_moa() {
        leave_the_desktop();
        let (app, folder) = open("about");
        let about = app.state.borrow().scene.strings().about;
        assert_eq!(title(&app), None);
        choose(&app, 1);
        assert_eq!(title(&app), Some(about));
        press(&app, 0, VK_ESCAPE);
        assert_eq!(title(&app), None);
        close(&app, folder);
    }

    #[test]
    fn the_settings_replace_the_information_about_moa() {
        leave_the_desktop();
        let (app, folder) = open("entries");
        let strings = app.state.borrow().scene.strings();
        let has_keys = || app.state.borrow().ui.panel_has_keys();
        let shortcut = |app: &App| press(app, Mods::CTRL, VK_OEM_COMMA);
        let ways: [fn(&App); 2] = [shortcut, |app| choose(app, 2)];
        app.state.borrow_mut().ui.open_panel(Page::Terminal);
        let mut shown = Vec::new();
        for open_settings in ways {
            for in_panel in [true, false] {
                choose(&app, 1);
                assert_eq!(title(&app), Some(strings.about));
                if !in_panel {
                    app.state.borrow_mut().act(Action::SwitchFocus);
                }
                assert_eq!(has_keys(), in_panel);
                open_settings(&app);
                shown.push((title(&app), has_keys()));
            }
        }
        assert_eq!(shown, [(Some(strings.terminal), true); 4]);
        // Once they are shown, it closes them.
        shortcut(&app);
        assert_eq!(title(&app), None);
        close(&app, folder);
    }

    #[test]
    fn a_file_that_does_not_open_is_a_problem_people_see() {
        leave_the_desktop();
        let (app, folder) = open("licenses");
        // Nothing puts the file next to a test program.
        ask(&app, UiAction::OpenLicenses);
        let state = app.state.borrow();
        let banner = state.ui.banner().unwrap();
        assert_eq!(banner.kind, BannerKind::Problem);
        assert!(banner.text.contains(LICENSES), "{}", banner.text);
        drop(state);
        close(&app, folder);
    }

    #[test]
    fn the_notice_of_a_new_version_leads_to_its_page() {
        // Under another window nothing would be drawn, and the notice would stay.
        leave_the_desktop();
        let (app, folder) = open("update");
        let offers = || app.state.borrow().ui.offers(BannerAction::Update);
        let find = |found: Status| {
            let (sender, receiver) = channel();
            sender.send(found).unwrap();
            app.state.borrow_mut().newer = Some(receiver);
            app.step(Some(Duration::ZERO));
        };
        for found in [Status::Latest, Status::Failed] {
            find(found);
            assert!(app.state.borrow().ui.banner().is_none());
        }

        let page = "https://github.com/someone/moa/releases/tag/v9.8.7";
        find(Status::Newer(Release::parse(page).unwrap()));
        assert!(offers());
        {
            let mut state = app.state.borrow_mut();
            assert!(state.ui.banner().unwrap().text.contains("9.8.7"));
            let (x, y) = state.ui.banner_button(1, &state.scene.model());
            let at = (x * state.scale, y * state.scale);
            state.pointer_down(MouseButton::Left, at);
            state.pointer_up(MouseButton::Left, at);
            // Taken out here, because carrying it out opens a browser.
            let effects = mem::take(&mut state.effects);
            let pages = effects.iter().filter_map(|effect| match effect {
                Effect::Update(release) => Some(release.page()),
                _ => None,
            });
            assert_eq!(pages.collect::<Vec<_>>(), [page]);
        }
        assert!(!offers());
        step_until(&app, "the notice to go", || {
            app.state.borrow().ui.banner().is_none()
        });
        assert!(unsafe { IsWindow(Some(app.window())) }.as_bool());
        close(&app, folder);
    }

    fn newer() -> Status {
        let page = "https://github.com/someone/moa/releases/tag/v9.8.7";
        Status::Newer(Release::parse(page).unwrap())
    }

    /// Takes the place of GitHub, and answers when the test sends something.
    fn hold_look(app: &App) -> Sender<Status> {
        let (sender, receiver) = channel();
        app.state.borrow_mut().newer = Some(receiver);
        sender
    }

    fn known(app: &App) -> Status {
        app.state.borrow().scene.update.clone()
    }

    fn has_notice(app: &App) -> bool {
        app.state.borrow().ui.banner().is_some()
    }

    #[test]
    fn people_who_look_for_a_new_version_get_the_answer_in_the_panel_only() {
        leave_the_desktop();
        let config = "check_updates = false";
        let (app, folder) = open_set("look", "cmd.exe /k prompt $G", config);
        let looks: [(fn() -> Status, Status); 3] = [
            (|| Status::Latest, Status::Latest),
            (|| Status::Failed, Status::Failed),
            (newer, newer()),
        ];
        for (look, found) in looks {
            app.state.borrow_mut().look = look;
            ask(&app, UiAction::LookForUpdate);
            assert_eq!(known(&app), Status::Looking);
            step_until(&app, "the answer", || known(&app) != Status::Looking);
            assert_eq!(known(&app), found);
            assert!(!has_notice(&app), "{found:?}");
        }
        // The look of today, which has a notice, is still to come.
        assert!(update::is_due(&folder));

        for _ in 0..2 {
            let mut state = app.state.borrow_mut();
            state.respond(Response {
                actions: vec![UiAction::OpenDownload],
                ..Default::default()
            });
            // Taken out here, because carrying it out opens a browser.
            let effects = mem::take(&mut state.effects);
            let opens = |effect: &Effect| matches!(effect, Effect::Update(_));
            assert_eq!(effects.iter().filter(|effect| opens(effect)).count(), 1);
        }
        close(&app, folder);
    }

    #[test]
    fn a_look_of_moa_itself_tells_what_it_found_and_hides_that_it_failed() {
        leave_the_desktop();
        let (app, folder) = open("daily");
        let find = |found: Status| {
            hold_look(&app).send(found).unwrap();
            app.step(Some(Duration::ZERO));
        };
        find(Status::Failed);
        assert_eq!(known(&app), Status::Unknown);
        find(Status::Latest);
        assert_eq!(known(&app), Status::Latest);
        assert!(!has_notice(&app));
        find(newer());
        find(Status::Failed);
        assert_eq!(known(&app), newer());
        assert!(app.state.borrow().ui.offers(BannerAction::Update));
        // Its page is gone, so nothing may lead there.
        find(Status::Latest);
        assert_eq!(known(&app), Status::Latest);
        assert!(!app.state.borrow().ui.offers(BannerAction::Update));
        close(&app, folder);
    }

    #[test]
    fn only_one_look_for_a_new_version_runs_at_a_time() {
        leave_the_desktop();
        let (app, folder) = open("join");
        app.state.borrow_mut().look = || Status::Latest;
        for found in [Status::Failed, newer()] {
            let running = hold_look(&app);
            app.step(Some(Duration::ZERO));
            ask(&app, UiAction::LookForUpdate);
            // The daily one comes due while people wait.
            app.state.borrow_mut().update_at = Some(Instant::now());
            app.step(Some(Duration::ZERO));
            assert_eq!(known(&app), Status::Looking);
            running.send(found.clone()).unwrap();
            step_until(&app, "the answer", || known(&app) != Status::Looking);
            assert_eq!(known(&app), found);
            assert!(!has_notice(&app), "{found:?}");
        }
        // Nor did it use up the look of today.
        app.state.borrow_mut().look = newer;
        app.state.borrow_mut().update_at = Some(Instant::now());
        step_until(&app, "the notice", || has_notice(&app));
        assert!(!update::is_due(&folder));
        close(&app, folder);
    }

    #[test]
    fn a_dialog_shows_the_beginning_of_a_paste() {
        assert_eq!(preview("one\r\n\ttwo"), "one\n two");
        let long = format!("{}\n{}", "가".repeat(81), "x\n".repeat(9));
        let shown = preview(&long);
        assert!(shown.starts_with(&format!("{}…\nx\n", "가".repeat(80))));
        assert!(shown.ends_with("x\n…"));
        assert_eq!(shown.lines().count(), 7);
    }
}
