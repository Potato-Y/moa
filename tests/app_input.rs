//! The real window with the installed Korean input method, and a program inside that records every
//! byte it gets. The window never becomes active, and nothing here is global input.

use moa::{
    app::{App, Args, clipboard},
    keys::Action,
    model::{CellText, CellWidth, PixelRect},
};
use std::{
    env, fs,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{Mutex, MutexGuard, Once},
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    System::Console::*,
    UI::{
        HiDpi::GetDpiForWindow,
        Input::{Ime::*, KeyboardAndMouse::*},
        WindowsAndMessaging::*,
    },
};

const PATIENCE: Duration = Duration::from_secs(20);

struct Running {
    app: Rc<App>,
    folder: PathBuf,
    /// Windows, keyboard focus, and the clipboard are shared.
    _turn: MutexGuard<'static, ()>,
}

impl Running {
    /// Starts the recorder, which first prints `greeting`.
    fn start(greeting: &str) -> Self {
        static TURN: Mutex<()> = Mutex::new(());
        let turn = TURN.lock().unwrap_or_else(|error| error.into_inner());
        bundle_console();
        let folder = env::temp_dir().join(format!("moa-app-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        for tab in ["one", "two", "config"] {
            fs::create_dir_all(folder.join(tab)).unwrap();
        }
        fs::write(folder.join("one/greeting"), greeting).unwrap();
        fs::write(folder.join("two/greeting"), "").unwrap();
        let config = format!(
            "shell = {}\nstart_dir = {}\nconfirm_close = false\n",
            child_command(),
            folder.join("two").display()
        );
        fs::write(folder.join("config/config"), config).unwrap();

        let args = Args {
            config_dir: Some(folder.join("config")),
            dir: Some(folder.join("one")),
            command: None,
        };
        let app = App::open(args, SW_SHOWNOACTIVATE).unwrap();
        let running = Self {
            app,
            folder,
            _turn: turn,
        };
        // Focus inside this thread, which leaves the active window of the desktop alone.
        let _ = unsafe { SetFocus(Some(running.window())) };
        running.until_text("ready");
        running
    }

    fn window(&self) -> HWND {
        self.app.window()
    }

    fn until(&self, what: &str, mut done: impl FnMut() -> bool) {
        let started = Instant::now();
        while !done() {
            assert!(
                started.elapsed() < PATIENCE,
                "waited for {what}\nscreen:\n{}\ngot: {:?} {:?}",
                self.screen(),
                self.received("one"),
                self.received("two")
            );
            assert!(self.app.step(Some(Duration::from_millis(20))));
        }
    }

    fn until_text(&self, text: &str) {
        self.until(text, || self.screen().contains(text));
    }

    /// Waits until the recorder has as much as `expected`, and a little longer for what should not
    /// come.
    fn expect(&self, tab: &str, expected: &str) {
        self.until(expected, || self.received(tab).len() >= expected.len());
        self.run_for(Duration::from_millis(200));
        assert_eq!(self.received(tab), expected);
    }

    fn run_for(&self, time: Duration) {
        let started = Instant::now();
        while started.elapsed() < time {
            self.app.step(Some(Duration::from_millis(10)));
        }
    }

    fn received(&self, tab: &str) -> String {
        fs::read_to_string(self.folder.join(tab).join("received")).unwrap_or_default()
    }

    fn screen(&self) -> String {
        let mut out = String::new();
        for line in self.app.frame().unwrap_or_default().lines {
            for cell in line.cells {
                match cell.text {
                    CellText::Empty if cell.width == CellWidth::Spacer => {}
                    CellText::Empty => out.push(' '),
                    CellText::Char(char) => out.push(char),
                    CellText::Cluster(text) => out.push_str(&text),
                }
            }
            out.truncate(out.trim_end().len());
            out.push('\n');
        }
        out
    }

    fn send(&self, message: u32, wparam: usize, lparam: isize) -> LRESULT {
        unsafe {
            SendMessageW(
                self.window(),
                message,
                Some(WPARAM(wparam)),
                Some(LPARAM(lparam)),
            )
        }
    }

    /// A key as the keyboard would queue it.
    fn key(&self, key: VIRTUAL_KEY) {
        let scan = unsafe { MapVirtualKeyW(key.0.into(), MAPVK_VK_TO_VSC) };
        let info = (1 | scan << 16) as isize;
        for (message, info) in [(WM_KEYDOWN, info), (WM_KEYUP, info | 0xC000_0000)] {
            let (key, info) = (WPARAM(key.0.into()), LPARAM(info));
            unsafe { PostMessageW(Some(self.window()), message, key, info) }.unwrap();
        }
    }

    /// Text the way other programs post it.
    fn post(&self, text: &str) {
        for unit in text.encode_utf16() {
            let unit = WPARAM(unit.into());
            unsafe { PostMessageW(Some(self.window()), WM_CHAR, unit, LPARAM(1)) }.unwrap();
        }
    }

    /// The middle of a cell, as the pointer messages carry it.
    fn cell(&self, col: u32, row: u32) -> isize {
        let ((left, top), (width, height)) = self.app.grid();
        let x = left as u32 + col * width + width / 2;
        let y = top as u32 + row * height + height / 2;
        (y << 16 | x) as isize
    }

    /// Turns Hangul on. False without a Korean input method.
    fn hangul(&self) -> bool {
        let korean = unsafe {
            let layout = GetKeyboardLayout(0);
            layout.0 as usize & 0x3ff == 0x12 && ImmIsIME(layout).as_bool()
        };
        if !korean {
            eprintln!("skipped: no Korean input method on this machine");
            return false;
        }
        self.context(|context| unsafe {
            assert!(ImmSetOpenStatus(context, true).as_bool());
            let mode = IME_SENTENCE_MODE(0);
            assert!(ImmSetConversionStatus(context, IME_CMODE_NATIVE, mode).as_bool());
        });
        self.run_for(Duration::from_millis(50));
        true
    }

    fn context<T>(&self, work: impl FnOnce(HIMC) -> T) -> T {
        unsafe {
            let context = ImmGetContext(self.window());
            assert!(!context.is_invalid());
            let result = work(context);
            let _ = ImmReleaseContext(self.window(), context);
            result
        }
    }

    /// Lets the input method compose `text`.
    fn compose(&self, text: &str) {
        let units: Vec<u16> = text.encode_utf16().collect();
        let bytes = size_of_val(&units[..]) as u32;
        self.context(|context| unsafe {
            let text = Some(units.as_ptr().cast());
            assert!(ImmSetCompositionStringW(context, SCS_SETSTR, text, bytes, None, 0).as_bool());
        });
        self.run_for(Duration::from_millis(60));
    }

    fn complete(&self) {
        self.context(|context| unsafe {
            assert!(ImmNotifyIME(context, NI_COMPOSITIONSTR, CPS_COMPLETE, 0).as_bool());
        });
    }

    fn composition(&self) -> Option<(String, PixelRect)> {
        self.app.composition()
    }

    /// Where a composition at a cell should be.
    fn at_cell(&self, col: u32, row: u32) -> (u32, u32) {
        let ((left, top), (width, height)) = self.app.grid();
        (left as u32 + col * width, top as u32 + row * height)
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        // Fails for a window that a test already closed.
        if unsafe { DestroyWindow(self.window()) }.is_ok() {
            while self.app.step(Some(Duration::from_millis(1))) {}
        }
        // The programs inside may hold their folders for another moment.
        for _ in 0..50 {
            if fs::remove_dir_all(&self.folder).is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

/// Puts the console moa ships with where moa looks for it.
fn bundle_console() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let exe = env::current_exe().unwrap();
        for file in ["conpty.dll", "OpenConsole.exe"] {
            let target = exe.with_file_name(file);
            if !target.exists() {
                fs::copy(Path::new(env!("OUT_DIR")).join(file), target).unwrap();
            }
        }
    });
}

fn child_command() -> String {
    let program = env::current_exe().unwrap();
    format!(
        "\"{}\" child --exact --ignored --nocapture",
        program.display()
    )
}

#[test]
fn a_composition_shows_and_arrives_once() {
    let running = Running::start("\x1b[4;7H");
    if !running.hangul() {
        return;
    }
    for text in ["ㅎ", "하", "한"] {
        running.compose(text);
        let (shown, area) = running.composition().unwrap();
        assert_eq!(shown, text);
        assert_eq!((area.x, area.y), running.at_cell(6, 3));
    }
    assert_eq!(running.received("one"), "");
    running.complete();
    running.expect("one", "한");
    assert_eq!(running.composition(), None);
}

#[test]
fn a_hidden_cursor_still_holds_the_composition() {
    let running = Running::start("\x1b[?25l\x1b[6;12H");
    if !running.hangul() {
        return;
    }
    running.compose("글");
    assert!(!running.app.frame().unwrap().cursor.visible);
    let (_, area) = running.composition().unwrap();
    assert_eq!((area.x, area.y), running.at_cell(11, 5));
    running.complete();
    running.expect("one", "글");
}

#[test]
fn a_click_comes_after_the_syllable() {
    let running = Running::start("");
    if !running.hangul() {
        return;
    }
    running.compose("한");
    running.send(WM_LBUTTONDOWN, 1, running.cell(20, 8));
    running.send(WM_LBUTTONUP, 0, running.cell(20, 8));
    running.expect("one", "한\x1b[<0;21;9M\x1b[<0;21;9m");
}

#[test]
fn fast_moves_are_reported_together() {
    let running = Running::start("\x1b[?1003h");
    let moves = 40;
    let started = Instant::now();
    for col in 0..moves {
        running.send(WM_MOUSEMOVE, 0, running.cell(col, 3));
    }
    let steps = started.elapsed().as_millis() / 16 + 2;
    running.send(WM_LBUTTONDOWN, 1, running.cell(moves, 3));
    running.send(WM_LBUTTONUP, 0, running.cell(moves, 3));
    // The last move comes before the click, and nothing after it.
    let end = "\x1b[<35;40;4M\x1b[<0;41;4M\x1b[<0;41;4m";
    running.until(end, || running.received("one").ends_with(end));
    let reports = running.received("one").matches("\x1b[<35").count();
    assert!(reports as u128 <= steps, "{reports} reports, {steps} steps");

    // A move that nothing follows arrives too.
    running.send(WM_MOUSEMOVE, 0, running.cell(5, 5));
    running.send(WM_MOUSEMOVE, 0, running.cell(6, 5));
    let end = "\x1b[<35;7;6M";
    running.until(end, || running.received("one").ends_with(end));
}

#[test]
fn a_waiting_move_comes_before_what_is_typed() {
    let running = Running::start("\x1b[?1003h");
    running.send(WM_MOUSEMOVE, 0, running.cell(1, 3));
    running.send(WM_MOUSEMOVE, 0, running.cell(2, 3));
    running.send(WM_CHAR, 'x' as usize, 1);
    running.expect("one", "\x1b[<35;2;4M\x1b[<35;3;4Mx");
}

#[test]
fn a_release_stays_in_the_tab_of_its_press() {
    let running = Running::start("");
    running.app.run(Action::NewTab);
    running.until_text("ready");
    running.app.run(Action::PreviousTab);
    running.send(WM_LBUTTONDOWN, 1, running.cell(4, 4));
    running.app.run(Action::NextTab);
    running.send(WM_LBUTTONUP, 0, running.cell(4, 4));
    running.expect("one", "\x1b[<0;5;5M\x1b[<0;5;5m");
    assert_eq!(running.received("two"), "");
}

#[test]
fn enter_comes_after_the_syllable() {
    let running = Running::start("");
    if !running.hangul() {
        return;
    }
    running.compose("한");
    running.key(VK_RETURN);
    running.expect("one", "한\r");
    running.compose("글");
    // Shift is part of typing a double consonant.
    running.send(WM_KEYDOWN, VK_SHIFT.0.into(), 0x002A_0001);
    assert_eq!(running.composition().unwrap().0, "글");
    running.key(VK_SPACE);
    running.expect("one", "한\r글 ");
}

#[test]
fn a_paste_comes_after_the_syllable() {
    let running = Running::start("");
    if !running.hangul() {
        return;
    }
    // Only text can be put back afterwards. Windows offers it in up to four formats.
    let before = clipboard::read(running.window()).unwrap();
    let formats = unsafe { windows::Win32::System::DataExchange::CountClipboardFormats() };
    if formats > if before.is_some() { 4 } else { 0 } {
        eprintln!("skipped: the clipboard holds something other than text");
        return;
    }
    running.compose("한");
    clipboard::write(running.window(), "붙임").unwrap();
    running.app.run(Action::Paste);
    clipboard::write(running.window(), &before.unwrap_or_default()).unwrap();
    running.expect("one", "한\x1b[200~붙임\x1b[201~");
}

#[test]
fn a_syllable_stays_in_its_tab() {
    let running = Running::start("");
    if !running.hangul() {
        return;
    }
    running.app.run(Action::NewTab);
    running.until_text("ready");
    running.app.run(Action::PreviousTab);
    running.run_for(Duration::from_millis(100));
    let (one, two) = (running.received("one"), running.received("two"));
    running.compose("한");
    running.app.run(Action::NextTab);
    running.expect("one", &format!("{one}한"));
    assert_eq!(running.received("two"), two);
    running.compose("글");
    running.complete();
    running.expect("two", &format!("{two}글"));
}

#[test]
fn the_panel_gets_keys_and_hangul_comes_back() {
    let running = Running::start("");
    if !running.hangul() {
        return;
    }
    let mode = || {
        running.context(|context| unsafe {
            let (mut conversion, mut sentence) = Default::default();
            let known = ImmGetConversionStatus(context, Some(&mut conversion), Some(&mut sentence));
            assert!(known.as_bool());
            (ImmGetOpenStatus(context).as_bool(), conversion)
        })
    };
    let before = mode();
    running.compose("한");
    running.app.run(Action::Settings);
    running.expect("one", "한");
    assert_eq!(running.composition(), None);
    let off = unsafe { ImmGetContext(running.window()) };
    assert!(off.is_invalid(), "the input method would take the letters");
    for letter in [VK_L, VK_I] {
        running.key(letter);
    }
    running.key(VK_ESCAPE);
    running.key(VK_ESCAPE);
    running.run_for(Duration::from_millis(100));

    assert_eq!(mode(), before);
    running.compose("글");
    running.key(VK_SPACE);
    running.expect("one", "한글 ");
}

#[test]
fn the_terminal_can_be_used_next_to_the_open_panel() {
    let running = Running::start("");
    let click = "\x1b[<0;3;4M\x1b[<0;3;4m";
    running.key(VK_F6);
    running.expect("one", "\x1b[17~");

    running.app.run(Action::Settings);
    running.key(VK_L);
    // Keys are posted, and a click that is sent would overtake them.
    running.run_for(Duration::from_millis(100));
    running.send(WM_LBUTTONDOWN, 1, running.cell(2, 3));
    running.send(WM_LBUTTONUP, 0, running.cell(2, 3));
    running.key(VK_UP);
    let mut expected = format!("\x1b[17~{click}\x1b[A");
    running.expect("one", &expected);

    // To the panel, where keys and text stay, and back.
    running.key(VK_F6);
    running.key(VK_UP);
    running.post("x");
    running.key(VK_F6);
    running.key(VK_DOWN);
    expected += "\x1b[B";
    running.expect("one", &expected);

    if running.hangul() {
        running.compose("한");
        running.key(VK_F6);
        expected += "한";
        running.expect("one", &expected);
        let off = unsafe { ImmGetContext(running.window()) };
        assert!(off.is_invalid(), "the input method would take the letters");
        // The shortcut for the settings goes there too.
        running.key(VK_F6);
        running.run_for(Duration::from_millis(100));
        running.app.run(Action::Settings);
        running.key(VK_UP);
        // The first one clears the search for the L.
        running.key(VK_ESCAPE);
        running.key(VK_ESCAPE);
        running.run_for(Duration::from_millis(100));
        running.compose("글");
        running.complete();
        expected += "글";
        running.expect("one", &expected);
    }
}

#[test]
fn a_syllable_survives_a_window_that_gets_narrow() {
    let running = Running::start("");
    if !running.hangul() {
        return;
    }
    let resize = |width: i32| {
        let dpi = unsafe { GetDpiForWindow(running.window()) } as i32;
        let (width, height) = (width * dpi / 96, 500 * dpi / 96);
        let flags = SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE;
        unsafe { SetWindowPos(running.window(), None, 0, 0, width, height, flags) }.unwrap();
        running.run_for(Duration::from_millis(100));
    };
    resize(1000);
    running.app.run(Action::Settings);
    running.key(VK_F6);
    running.run_for(Duration::from_millis(100));
    running.compose("한");
    // The panel covers the terminal now and has the keyboard.
    resize(420);
    let off = unsafe { ImmGetContext(running.window()) };
    assert!(off.is_invalid(), "the input method would take the letters");
    running.expect("one", "한");
    resize(1000);
    running.compose("글");
    running.complete();
    running.expect("one", "한글");
}

#[test]
fn injected_text_keeps_its_order() {
    let running = Running::start("");
    running.post("가🙂b");
    running.key(VK_RETURN);
    running.key(VK_X);
    running.expect("one", "가🙂b\rx");
}

#[test]
fn text_and_enters_from_another_program_keep_their_order() {
    let running = Running::start("");
    for line in ["가", "나다", "라"] {
        running.post(line);
        running.key(VK_RETURN);
    }
    running.expect("one", "가\r나다\r라\r");
}

#[test]
fn text_and_enters_keep_their_order_while_others_send_messages() {
    let running = Running::start("");
    let window = running.window().0 as usize;
    // Ends with the window.
    std::thread::spawn(move || {
        let window = HWND(window as _);
        while unsafe { IsWindow(Some(window)) }.as_bool() {
            unsafe { SendMessageW(window, WM_NULL, None, None) };
        }
    });
    let mut expected = String::new();
    for _ in 0..30 {
        for line in ["가", "나다", "라"] {
            running.post(line);
            running.key(VK_RETURN);
        }
        expected += "가\r나다\r라\r";
        running.until("a round", || {
            running.received("one").len() >= expected.len()
        });
    }
    running.expect("one", &expected);
}

#[test]
fn text_and_enters_that_arrive_during_a_key_keep_their_order() {
    let running = Running::start("");
    let window = running.window().0 as usize;
    std::thread::spawn(move || {
        let window = HWND(window as _);
        let post = |message, key: usize, info| {
            unsafe { PostMessageW(Some(window), message, WPARAM(key), LPARAM(info)) }.unwrap();
        };
        for _ in 0..500 {
            post(WM_CHAR, 'x' as usize, 1);
            post(WM_KEYDOWN, VK_RETURN.0.into(), 0x001C_0001);
            // Goes on when the window looks for messages.
            unsafe { SendMessageW(window, WM_NULL, None, None) };
        }
    });
    running.expect("one", &"x\r".repeat(500));
}

#[test]
fn a_tab_that_ends_leaves_a_syllable_in_another_alone() {
    let running = Running::start("");
    if !running.hangul() {
        return;
    }
    running.app.run(Action::NewTab);
    running.until_text("ready");
    running.key(VK_ESCAPE);
    running.key(VK_Q);
    // Handles both keys, but not yet the end they cause.
    running.app.step(Some(Duration::ZERO));
    running.app.run(Action::PreviousTab);
    running.compose("하");
    running.run_for(Duration::from_millis(1500));
    assert_eq!(running.composition().unwrap().0, "하");
    assert_eq!(running.received("one"), "");
}

#[test]
fn a_program_that_ends_closes_the_window() {
    let running = Running::start("");
    running.key(VK_ESCAPE);
    running.key(VK_Q);
    let started = Instant::now();
    while running.app.step(Some(Duration::from_millis(20))) {
        assert!(started.elapsed() < PATIENCE);
    }
}

/// Prints the greeting and `ready`, reports the pointer, and writes what it gets to `received`.
/// Escape and then q end it.
#[test]
#[ignore = "runs inside the other tests"]
fn child() {
    let Ok(greeting) = fs::read_to_string("greeting") else {
        return;
    };
    let input = unsafe {
        let input = GetStdHandle(STD_INPUT_HANDLE).unwrap();
        SetConsoleMode(input, ENABLE_VIRTUAL_TERMINAL_INPUT).unwrap();
        SetConsoleOutputCP(65001).unwrap();
        let output = GetStdHandle(STD_OUTPUT_HANDLE).unwrap();
        let modes = ENABLE_PROCESSED_OUTPUT
            | ENABLE_WRAP_AT_EOL_OUTPUT
            | ENABLE_VIRTUAL_TERMINAL_PROCESSING;
        SetConsoleMode(output, modes).unwrap();
        input
    };
    print!("\x1b[2J\x1b[H\x1b[?2004h\x1b[?1000h\x1b[?1006hready{greeting}");
    std::io::Write::flush(&mut std::io::stdout()).unwrap();
    let mut received = Vec::new();
    loop {
        let mut buffer = [0u16; 4096];
        let mut len = 0;
        let (at, count) = (buffer.as_mut_ptr().cast(), buffer.len() as u32);
        unsafe { ReadConsoleW(input, at, count, &mut len, None) }.unwrap();
        received.extend_from_slice(&buffer[..len as usize]);
        let text = String::from_utf16_lossy(&received);
        if text.ends_with("\x1bq") {
            return;
        }
        // Whole or not at all, so that a reader never sees half.
        fs::write("receiving", text).unwrap();
        fs::rename("receiving", "received").unwrap();
    }
}
