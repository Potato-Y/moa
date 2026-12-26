//! Sessions with a real program in a real pseudoconsole. This test program is also the program
//! that runs inside: `child` does what the variable `MOA_TEST_CHILD` says.

use moa::{
    model::*,
    session::{Paste, Session, SessionEvent, SpawnOptions},
};
use std::{
    env, fs,
    io::{Write, stdout},
    path::Path,
    sync::{
        Mutex, MutexGuard, Once,
        mpsc::{Receiver, channel},
    },
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{CloseHandle, ERROR_FILE_NOT_FOUND, ERROR_SUCCESS},
        System::{
            Console::*,
            Diagnostics::ToolHelp::*,
            Registry::*,
            Threading::{GetCurrentProcessId, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION},
        },
    },
    core::{HSTRING, PCWSTR, w},
};

const SIZE: GridSize = GridSize {
    cols: 100,
    rows: 30,
    cell_width: 10,
    cell_height: 20,
};
/// A console hands over input one record at a time, so a slow machine needs a while for a megabyte.
const PATIENCE: Duration = Duration::from_secs(120);

struct Running {
    session: Session,
    wakes: Receiver<()>,
    events: Vec<SessionEvent>,
    /// The tests share one machine and count its processes.
    _turn: MutexGuard<'static, ()>,
}

impl Running {
    fn start(command: String, env: &[(&str, &str)]) -> Self {
        static TURN: Mutex<()> = Mutex::new(());
        let turn = TURN.lock().unwrap_or_else(|error| error.into_inner());
        bundle_console();
        let (sender, wakes) = channel();
        let options = SpawnOptions {
            command: Some(command),
            env: env
                .iter()
                .map(|(name, value)| (name.to_string(), value.to_string()))
                .collect(),
            scrollback_lines: 1000,
            ..SpawnOptions::default()
        };
        let session = Session::spawn(&options, SIZE, &theme(), move || {
            let _ = sender.send(());
        });
        Self {
            session: session.unwrap(),
            wakes,
            events: Vec::new(),
            _turn: turn,
        }
    }

    fn child(role: &str) -> Self {
        Self::start(child_command(), &[("MOA_TEST_CHILD", role)])
    }

    /// Runs the session the way the app does: asleep until a wake.
    fn until(&mut self, what: &str, mut done: impl FnMut(&mut Self) -> bool) {
        let deadline = Instant::now() + PATIENCE;
        loop {
            while self.session.pump(Duration::from_millis(5)).more {}
            self.events.extend(self.session.take_events());
            if done(self) {
                return;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            assert!(
                self.wakes.recv_timeout(left).is_ok(),
                "waited for {what}, screen:\n{}",
                self.screen()
            );
        }
    }

    fn until_text(&mut self, text: &str) {
        self.until(text, |running| running.screen().contains(text));
    }

    fn until_exit(&mut self, code: u32) {
        self.until("exit", |running| {
            matches!(running.events.last(), Some(SessionEvent::Exited(_)))
        });
        assert_eq!(self.events.pop(), Some(SessionEvent::Exited(code)));
    }

    /// Looks again and again, because programs also start and end without output.
    fn until_busy(&mut self, busy: bool) {
        let started = Instant::now();
        while self.session.has_running_program() != busy {
            let late = started.elapsed() > PATIENCE;
            assert!(!late, "waited for busy {busy}, screen:\n{}", self.screen());
            std::thread::sleep(Duration::from_millis(20));
            while self.session.pump(Duration::from_millis(5)).more {}
        }
    }

    fn screen(&mut self) -> String {
        let mut out = String::new();
        for line in &self.session.frame().lines {
            for cell in &line.cells {
                match &cell.text {
                    CellText::Empty if cell.width == CellWidth::Spacer => {}
                    CellText::Empty => out.push(' '),
                    CellText::Char(char) => out.push(*char),
                    CellText::Cluster(text) => out.push_str(text),
                }
            }
            out.truncate(out.trim_end().len());
            out.push('\n');
        }
        out
    }

    fn key(&mut self, char: char) {
        let key = |action, text: &str| KeyInput {
            action,
            virtual_key: char.to_ascii_uppercase() as u16,
            scan_code: 0,
            extended: false,
            mods: Mods::default(),
            text: text.into(),
        };
        assert!(self.session.key(&key(KeyAction::Press, &char.to_string())));
        self.session.key(&key(KeyAction::Release, ""));
    }

    fn motion(&mut self, col: u16, row: u16) {
        let input = MouseInput {
            action: MouseAction::Motion,
            button: None,
            x: f32::from(col) * 10.0 + 5.0,
            y: f32::from(row) * 20.0 + 5.0,
            mods: Mods::default(),
        };
        assert!(self.session.mouse(&input, false));
    }
}

fn theme() -> Theme {
    Theme {
        name: "test".into(),
        palette: [Rgb::default(); 16],
        background: Rgb::default(),
        foreground: Rgb::new(255, 255, 255),
        cursor: Rgb::default(),
        cursor_text: Rgb::default(),
        selection_background: Rgb::default(),
        selection_foreground: Rgb::default(),
    }
}

/// Puts the console moa ships with where moa looks for it. The one in Windows drops images, takes
/// minutes for the large paste, and loses parts of quick input.
fn bundle_console() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let exe = env::current_exe().unwrap();
        for file in ["conpty.dll", "OpenConsole.exe"] {
            let source = Path::new(env!("OUT_DIR")).join(file);
            let target = exe.with_file_name(file);
            if fs::read(&target).ok() != fs::read(&source).ok() {
                fs::copy(source, target).unwrap();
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
fn output_reaches_the_frame() {
    let mut running = Running::child("show");
    running.until_text("done");
    let screen = running.screen();
    let row = screen
        .lines()
        .position(|line| line.contains("한글"))
        .unwrap();
    let cells = &running.session.frame().lines[row].cells;
    let widths: Vec<_> = cells[..5].iter().map(|cell| cell.width).collect();
    use CellWidth::*;
    assert_eq!(widths, [Wide, Spacer, Wide, Spacer, Narrow]);
    assert_eq!(cells[2].text, CellText::Char('글'));

    let images = running.session.frame().images.clone();
    assert_eq!(images.len(), 2, "{images:?}");
    let raw = running.session.image(images[0].image).unwrap();
    assert_eq!((raw.width, raw.height), (2, 1));
    assert_eq!(raw.rgba, [1, 2, 3, 255, 4, 5, 6, 255]);
    let png = running.session.image(images[1].image).unwrap();
    assert_eq!((png.width, png.height), (2, 1));
    assert_eq!(png.rgba, [255, 0, 0, 255, 0, 0, 255, 128]);
    assert_eq!((images[1].width, images[1].height), (2, 1));
    let stale = ImageKey {
        generation: images[1].image.generation + 1,
        ..images[1].image
    };
    assert_eq!(running.session.image(stale), None);

    running.session.resize(GridSize {
        cols: 90,
        rows: 20,
        ..SIZE
    });
    running.key('q');
    running.until_text("size=90x20");
    running.until_exit(0);
}

#[test]
fn a_picture_appears_on_its_placeholders() {
    let mut running = Running::child("placeholders");
    running.until_text("done");
    let images = running.session.frame().images.clone();
    let half = |row, y| Placement {
        col: 5,
        row,
        width: 40,
        height: 20,
        source: PixelRect {
            x: 0,
            y,
            width: 2,
            height: 1,
        },
        ..images[0]
    };
    assert_eq!(images, [half(1, 0), half(2, 1)]);
    let picture = running.session.image(images[0].image).unwrap();
    assert_eq!(picture.rgba[..8], [1, 2, 3, 255, 4, 5, 6, 255]);
    assert!(running.screen().contains("\nleft      right\n"));
}

#[test]
fn large_pictures_survive_console_calls() {
    let mut running = Running::child("pictures");
    running.until_text("done");
    assert_eq!(running.screen().trim(), "done");
    let images = running.session.frame().images.clone();
    let mut ids: Vec<_> = images.iter().map(|image| image.image.id).collect();
    ids.sort();
    assert!(ids.iter().copied().eq(1..=PICTURES), "{ids:?}");
    for image in images {
        let picture = running.session.image(image.image).unwrap();
        assert_eq!((picture.width, picture.height), PICTURE_SIZE);
        let expected = distinct_pixels(image.image.id).flat_map(|[_, r, g, b]| [r, g, b, 255]);
        assert!(picture.rgba.iter().copied().eq(expected), "{image:?}");
    }
}

const PICTURES: u32 = 8;
const PICTURE_SIZE: (u32, u32) = (200, 150);

fn distinct_pixels(id: u32) -> impl Iterator<Item = [u8; 4]> {
    (0..PICTURE_SIZE.0 * PICTURE_SIZE.1).map(move |n| (id << 16 | n).to_be_bytes())
}

#[test]
fn a_program_that_asks_hears_the_name_in_its_environment() {
    let mut running = Running::child("name");
    running.until_text("done");
    let screen = running.screen();
    assert!(screen.contains("answer=ghostty 1.4.0\n"), "{screen}");
    assert!(screen.contains("environment=ghostty 1.4.0\n"), "{screen}");
}

#[test]
fn a_new_tab_has_the_path_windows_has_now() {
    let folder = format!(r"C:\moa-path-{}", std::process::id());
    let path = path_in_a_new_tab();
    assert!(!path.contains(&folder), "{folder} is already in {path}");
    let added = VolatilePath::add(&folder);
    let path = path_in_a_new_tab();
    assert!(path.contains(&folder), "{folder} is not in {path}");
    drop(added);
    let path = path_in_a_new_tab();
    assert!(!path.contains(&folder), "{folder} is still in {path}");
}

fn path_in_a_new_tab() -> String {
    let result = env::temp_dir().join(format!("moa-path-{}", std::process::id()));
    let mut running = Running::start(
        child_command(),
        &[
            ("MOA_TEST_CHILD", "path"),
            ("MOA_TEST_RESULT", result.to_str().unwrap()),
        ],
    );
    running.until_text("recorded");
    let path = fs::read_to_string(&result).unwrap();
    fs::remove_file(result).unwrap();
    path
}

/// A folder that Windows appends to the PATH of new programs. It is in the part of the registry
/// that is gone after signing out, so that not even a killed test changes the PATH for good.
struct VolatilePath;

impl VolatilePath {
    const KEY: PCWSTR = w!("Volatile Environment");
    const NAME: PCWSTR = w!("Path");

    fn add(folder: &str) -> Self {
        let (root, key, name) = (HKEY_CURRENT_USER, Self::KEY, Self::NAME);
        let found = unsafe { RegGetValueW(root, key, name, RRF_RT_ANY, None, None, None) };
        assert_eq!(found, ERROR_FILE_NOT_FOUND, "someone else uses this value");
        let folder = HSTRING::from(folder);
        let bytes = (folder.len() as u32 + 1) * 2;
        let data = folder.as_ptr().cast();
        let set = unsafe { RegSetKeyValueW(root, key, name, REG_SZ.0, Some(data), bytes) };
        assert_eq!(set, ERROR_SUCCESS);
        Self
    }
}

impl Drop for VolatilePath {
    fn drop(&mut self) {
        let _ = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, Self::KEY, Self::NAME) };
    }
}

#[test]
fn a_large_paste_arrives_whole() {
    let mut text = String::new();
    while text.len() < 1024 * 1024 {
        let line = format!("{} 번째 줄, 한글과 emoji 🙂 and ASCII\r\n", text.len());
        text.push_str(&line);
    }
    let result = env::temp_dir().join(format!("moa-paste-{}", std::process::id()));
    let mut running = Running::start(
        child_command(),
        &[
            ("MOA_TEST_CHILD", "record"),
            ("MOA_TEST_RESULT", result.to_str().unwrap()),
        ],
    );
    running.until_text("ready");

    let started = Instant::now();
    let mut expected = String::new();
    let noise = |running: &mut Running, expected: &mut String| {
        for n in 0..20 {
            running.key('a');
            running.motion(n, 3);
            running.session.focus(false);
            running.session.focus(true);
            running.session.commit_text("한");
            *expected += &format!("a\x1b[<35;{};4M\x1b[O\x1b[I한", n + 1);
        }
    };
    noise(&mut running, &mut expected);
    assert_eq!(running.session.paste(&text, false), Paste::Sent);
    // One character ends a line, or a shell sees two.
    let sent = text.replace("\r\n", "\n");
    expected += &format!("\x1b[200~{sent}\x1b[201~");
    noise(&mut running, &mut expected);
    running.session.commit_text("END");
    running.until_text("recorded");
    eprintln!("{} bytes in {:?}", expected.len(), started.elapsed());
    compare(&result, &expected);
}

#[test]
fn short_messages_keep_their_order() {
    let result = env::temp_dir().join(format!("moa-order-{}", std::process::id()));
    let mut running = Running::start(
        child_command(),
        &[
            ("MOA_TEST_CHILD", "record"),
            ("MOA_TEST_RESULT", result.to_str().unwrap()),
        ],
    );
    running.until_text("ready");
    let mut expected = String::new();
    for n in 0..500 {
        running.key('k');
        running.session.commit_text(&format!("{n}글"));
        let (col, row) = (n % 90, n % 20);
        running.motion(col, row);
        assert_eq!(running.session.paste(&format!("p{n}"), false), Paste::Sent);
        expected += &format!(
            "k{n}글\x1b[<35;{};{}M\x1b[200~p{n}\x1b[201~",
            col + 1,
            row + 1
        );
    }
    running.session.commit_text("END");
    running.until_text("recorded");
    compare(&result, &expected);
}

fn compare(result: &Path, expected: &str) {
    let received = fs::read_to_string(result).unwrap();
    fs::remove_file(result).unwrap();
    let received = received.strip_suffix("END").unwrap();
    let same = received
        .bytes()
        .zip(expected.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    let around = |text: &str| {
        let bytes = &text.as_bytes()[same.saturating_sub(40).min(text.len())..];
        String::from_utf8_lossy(&bytes[..bytes.len().min(120)]).into_owned()
    };
    assert!(
        received == expected,
        "{} of {} bytes, different at {same}: {:?} instead of {:?}",
        received.len(),
        expected.len(),
        around(received),
        around(expected)
    );
}

#[test]
fn the_last_output_comes_before_the_exit() {
    let mut running = Running::start("cmd.exe /c \"echo the tail& exit 7\"".into(), &[]);
    running.until_exit(7);
    assert!(running.screen().contains("the tail"));
    assert!(!running.session.pump(Duration::ZERO).changed);
    assert_eq!(running.session.take_events(), []);
}

#[test]
fn a_shell_with_a_program_is_noticed() {
    let mut alone = Running::child("record");
    alone.until_text("ready");
    assert!(!alone.session.has_running_program());
    drop(alone);
    let command = format!("cmd.exe /c \"{}\"", child_command());
    let mut busy = Running::start(command, &[("MOA_TEST_CHILD", "record")]);
    busy.until_text("ready");
    assert!(busy.session.has_running_program());
}

#[test]
fn git_bash_is_busy_only_with_a_program() {
    let bash = r"C:\Program Files\Git\bin\bash.exe";
    if !Path::new(bash).exists() {
        eprintln!("skipped: no Git Bash on this machine");
        return;
    }
    let mut running = Running::start(format!("\"{bash}\" --login -i"), &[]);
    running.until_text("$");
    running.until_busy(false);
    running.session.commit_text("sleep 60\r");
    running.until_busy(true);
    // A program that is just starting can miss the end of its console, and the other tests would
    // find it.
    running.session.commit_text("\x03");
    running.until_busy(false);
}

#[test]
fn dropping_a_busy_session_is_quick_and_complete() {
    let mut running = Running::child("flood");
    running.until("a process id", |running| {
        running.session.title().parse::<u32>().is_ok()
    });
    let child: u32 = running.session.title().parse().unwrap();
    // Without anyone reading, every queue on the way is full by now.
    std::thread::sleep(Duration::from_millis(500));
    running.session.paste(&"x".repeat(1024 * 1024), true);
    let started = Instant::now();
    let Running { session, _turn, .. } = running;
    drop(session);
    let took = started.elapsed();
    assert!(took < Duration::from_millis(50), "{took:?}");

    let started = Instant::now();
    while is_running(child) || !children().is_empty() {
        let late = started.elapsed() > Duration::from_secs(20);
        assert!(!late, "{child} or {:?}", children());
        std::thread::sleep(Duration::from_millis(20));
    }
    eprintln!("drop took {took:?}, all gone after {:?}", started.elapsed());
}

#[test]
fn a_shell_closed_while_it_starts_does_not_stay() {
    for _ in 0..5 {
        let Running { session, _turn, .. } = Running::start("cmd.exe".into(), &[]);
        session.close().unwrap().join().unwrap();
        let closed = Instant::now();
        while !children().is_empty() {
            let late = closed.elapsed() > Duration::from_secs(5);
            assert!(!late, "{:?}", children());
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

fn is_running(process: u32) -> bool {
    unsafe {
        OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process)
            .map(|handle| CloseHandle(handle).unwrap())
            .is_ok()
    }
}

/// Names and process ids.
fn children() -> Vec<(String, u32)> {
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).unwrap();
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut found = Vec::new();
        let mut next = Process32FirstW(snapshot, &mut entry);
        while next.is_ok() {
            if entry.th32ParentProcessID == GetCurrentProcessId() {
                let name = String::from_utf16_lossy(&entry.szExeFile);
                found.push((name.trim_end_matches('\0').into(), entry.th32ProcessID));
            }
            next = Process32NextW(snapshot, &mut entry);
        }
        CloseHandle(snapshot).unwrap();
        found
    }
}

/// `cargo test --release --test conpty -- --ignored --nocapture throughput`
#[test]
#[ignore = "a measurement"]
fn throughput() {
    let mut running = Running::child("bulk");
    let started = Instant::now();
    let mut busy = Duration::ZERO;
    let mut frames = 0;
    while !matches!(running.events.last(), Some(SessionEvent::Exited(_))) {
        running.wakes.recv_timeout(PATIENCE).unwrap();
        loop {
            let pump = Instant::now();
            let more = running.session.pump(Duration::from_millis(8)).more;
            busy += pump.elapsed();
            running.session.frame();
            frames += 1;
            if !more {
                break;
            }
        }
        let events = running.session.take_events();
        running.events.extend(events);
    }
    let megabytes = BULK_BYTES as f64 / 1e6;
    let total = started.elapsed().as_secs_f64();
    let pump = busy.as_secs_f64();
    println!(
        "{megabytes:.0} MB: {pump:.2} s in pump = {:.0} MB/s, {total:.2} s in all = {:.0} MB/s, \
         {frames} frames",
        megabytes / pump,
        megabytes / total
    );
}

const BULK_BYTES: usize = 100_000_000;

#[test]
#[ignore = "runs inside the other tests"]
fn child() {
    let Ok(role) = env::var("MOA_TEST_CHILD") else {
        return;
    };
    let console = unsafe {
        let input = GetStdHandle(STD_INPUT_HANDLE).unwrap();
        SetConsoleMode(input, ENABLE_VIRTUAL_TERMINAL_INPUT).unwrap();
        SetConsoleOutputCP(65001).unwrap();
        let output = GetStdHandle(STD_OUTPUT_HANDLE).unwrap();
        SetConsoleMode(
            output,
            ENABLE_PROCESSED_OUTPUT
                | ENABLE_WRAP_AT_EOL_OUTPUT
                | ENABLE_VIRTUAL_TERMINAL_PROCESSING,
        )
        .unwrap();
        (input, output)
    };
    let read = || {
        let mut buffer = vec![0u16; 16 * 1024];
        let mut len = 0;
        let (at, count) = (buffer.as_mut_ptr().cast(), buffer.len() as u32);
        unsafe { ReadConsoleW(console.0, at, count, &mut len, None) }.unwrap();
        buffer.truncate(len as usize);
        buffer
    };
    match role.as_str() {
        "show" => {
            println!("\x1b[2J\x1b[H한글.");
            println!("\x1b_Ga=T,f=24,s=2,v=1,i=1,q=2;AQIDBAUG\x1b\\");
            println!("\x1b_Ga=T,f=100,i=2,q=2;{PNG}\x1b\\");
            println!("done");
            read();
            let mut info = CONSOLE_SCREEN_BUFFER_INFO::default();
            unsafe { GetConsoleScreenBufferInfo(console.1, &mut info) }.unwrap();
            println!("size={}x{}", info.dwSize.X, info.dwSize.Y);
        }
        "placeholders" => {
            println!(
                "\x1b[2J\x1b[H\x1b_Ga=T,U=1,f=24,s=2,v=2,c=4,r=2,i=66051,q=2;AQIDBAUGBwgJCgsM\x1b\\"
            );
            // The marks count rows and columns from 0, and the color is the id of the image.
            let marks = ['\u{305}', '\u{30D}', '\u{30E}', '\u{310}'];
            for row in &marks[..2] {
                let cells = marks.map(|col| format!("\u{10EEEE}{row}{col}")).concat();
                println!("left \x1b[38;2;1;2;3m{cells}\x1b[39m right");
            }
            println!("done");
            read();
        }
        "pictures" => {
            println!("\x1b[2J");
            let writer = std::thread::spawn(write_pictures);
            // Some consoles pass this on to the terminal as a question, in the middle of a picture.
            while !writer.is_finished() {
                let mut info = CONSOLE_SCREEN_BUFFER_INFO::default();
                unsafe { GetConsoleScreenBufferInfo(console.1, &mut info) }.unwrap();
            }
            println!("done");
            read();
        }
        "name" => {
            println!("\x1b[2J\x1b[H\x1b[>q");
            let mut answer = String::new();
            while !answer.ends_with("\x1b\\") {
                answer += &String::from_utf16_lossy(&read());
            }
            let name = answer.trim_start_matches("\x1bP>|");
            println!("answer={}", name.trim_end_matches("\x1b\\"));
            let variable = |name| env::var(name).unwrap();
            let version = variable("TERM_PROGRAM_VERSION");
            println!("environment={} {version}", variable("TERM_PROGRAM"));
            println!("done");
            read();
        }
        "path" => {
            let path = env::var("PATH").unwrap();
            fs::write(env::var("MOA_TEST_RESULT").unwrap(), path).unwrap();
            println!("recorded");
            read();
        }
        "record" => {
            println!("\x1b[?2004h\x1b[?1003h\x1b[?1006h\x1b[?1004hready");
            let mut received = Vec::new();
            let end: Vec<u16> = "END".encode_utf16().collect();
            while !received.ends_with(&end) {
                received.extend(read());
            }
            let received = String::from_utf16_lossy(&received);
            fs::write(env::var("MOA_TEST_RESULT").unwrap(), received).unwrap();
            println!("recorded");
            read();
        }
        "flood" => {
            print!("\x1b]2;{}\x1b\\", std::process::id());
            loop {
                println!("{}", "flood ".repeat(100));
            }
        }
        "bulk" => {
            let mut block = String::new();
            for n in 0.. {
                block += &format!(
                    "\x1b[3{}m{n:06}\x1b[0m plain ASCII text, 한글 문장, \x1b[1mbold\x1b[0m {}\r\n",
                    n % 8,
                    "abcdefghij ".repeat(n % 6)
                );
                if block.len() >= 1_000_000 {
                    break;
                }
            }
            let mut left = BULK_BYTES;
            let mut output = stdout().lock();
            while left > 0 {
                output.write_all(block.as_bytes()).unwrap();
                left = left.saturating_sub(block.len());
            }
        }
        other => panic!("no role {other}"),
    }
}

fn write_pictures() {
    let digits = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let (width, height) = PICTURE_SIZE;
    for id in 1..=PICTURES {
        let mut data = String::new();
        for pixel in distinct_pixels(id) {
            let bits = u32::from_be_bytes(pixel) as usize;
            data.extend([18, 12, 6, 0].map(|at| digits[bits >> at & 63] as char));
        }
        let mut out = format!("\x1b[H\x1b_Ga=T,f=24,s={width},v={height},i={id},q=2,m=1;\x1b\\");
        for chunk in data.as_bytes().chunks(4096) {
            out += &format!("\x1b_Gm=1;{}\x1b\\", str::from_utf8(chunk).unwrap());
        }
        out += "\x1b_Gm=0;\x1b\\";
        stdout().write_all(out.as_bytes()).unwrap();
    }
}

/// Two pixels: opaque red and half transparent blue.
const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAIAAAABCAYAAAD0In+KAAAADklEQVR4nGP4z8AAQg0AD3oDfnfpf5cAAAAASUVORK5CYII=";
