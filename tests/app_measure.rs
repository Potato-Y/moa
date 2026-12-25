//! How fast the app is. Run it on a quiet machine with
//! `cargo test --release --test app_measure -- --ignored --nocapture --test-threads=1`.

use moa::{
    app::{App, Args},
    model::{CellText, Frame, GridSize},
    session::{Session, SpawnOptions},
    theme,
};
use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
    process::Command,
    rc::Rc,
    sync::mpsc::channel,
    time::{Duration, Instant, SystemTime},
};
use windows::Win32::{
    Foundation::{FILETIME, LPARAM, WPARAM},
    System::Threading::{GetCurrentProcess, GetProcessTimes},
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

const PATIENCE: Duration = Duration::from_secs(120);
/// From 1601, where Windows starts to count, to 1970.
const WINDOWS_TO_UNIX: Duration = Duration::from_secs(11_644_473_600);

fn open(name: &str, command: &str) -> (Rc<App>, PathBuf) {
    let exe = env::current_exe().unwrap();
    for file in ["conpty.dll", "OpenConsole.exe"] {
        let target = exe.with_file_name(file);
        if !target.exists() {
            fs::copy(Path::new(env!("OUT_DIR")).join(file), target).unwrap();
        }
    }
    let folder = env::temp_dir().join(format!("moa-{name}-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("config"), "confirm_close = false\n").unwrap();
    let args = Args {
        config_dir: Some(folder.clone()),
        dir: Some(folder.clone()),
        command: Some(command.into()),
    };
    (App::open(args, SW_SHOWNOACTIVATE).unwrap(), folder)
}

fn close(app: &App, folder: &Path) {
    unsafe { DestroyWindow(app.window()) }.unwrap();
    while app.step(None) {}
    let _ = fs::remove_dir_all(folder);
}

fn screen(app: &App) -> String {
    text(&app.frame().unwrap_or_default())
}

fn text(frame: &Frame) -> String {
    let mut out = String::new();
    for line in &frame.lines {
        for cell in &line.cells {
            match &cell.text {
                CellText::Char(char) => out.push(*char),
                CellText::Cluster(text) => out.push_str(text),
                CellText::Empty => out.push(' '),
            }
        }
        out.push('\n');
    }
    out
}

/// When the text was on the screen.
fn until(app: &App, done: impl Fn(&str) -> bool) -> Instant {
    let started = Instant::now();
    while !done(&screen(app)) {
        assert!(started.elapsed() < PATIENCE, "{}", screen(app));
        app.step(Some(Duration::from_millis(100)));
    }
    app.presented()
}

fn press(app: &App, key: VIRTUAL_KEY) {
    let info = 1 | unsafe { MapVirtualKeyW(key.0.into(), MAPVK_VK_TO_VSC) } << 16;
    let (key, info) = (WPARAM(key.0.into()), LPARAM(info as isize));
    unsafe { PostMessageW(Some(app.window()), WM_KEYDOWN, key, info) }.unwrap();
}

fn report(what: &str, mut times: Vec<f64>) {
    times.sort_by(f64::total_cmp);
    println!(
        "{what}: median {:.1} ms, {:.1} to {:.1}, {} runs",
        times[times.len() / 2],
        times[0],
        times[times.len() - 1],
        times.len()
    );
}

#[test]
#[ignore = "measures"]
fn start_to_prompt() {
    let exe = env::current_exe().unwrap();
    for shell in ["cmd.exe", "powershell.exe -NoLogo"] {
        let mut runs = [const { Vec::new() }; 2];
        for _ in 0..7 {
            let output = Command::new(&exe)
                .args(["one_start", "--exact", "--ignored", "--nocapture"])
                .env("MOA_MEASURE_SHELL", shell)
                .output()
                .unwrap();
            let output = String::from_utf8_lossy(&output.stdout).into_owned();
            let line = output
                .lines()
                .find_map(|line| line.split_once("start="))
                .unwrap();
            for (run, value) in runs.iter_mut().zip(line.1.split(' ')) {
                run.push(value.parse().unwrap());
            }
        }
        let [window, prompt] = runs;
        report(&format!("{shell}, process start to window"), window);
        report(&format!("{shell}, process start to prompt"), prompt);
    }
}

#[test]
#[ignore = "runs inside start_to_prompt"]
fn one_start() {
    let Ok(shell) = env::var("MOA_MEASURE_SHELL") else {
        return;
    };
    let since_start = || {
        let (mut created, mut other) = (FILETIME::default(), [FILETIME::default(); 3]);
        let [exit, kernel, user] = &mut other;
        unsafe { GetProcessTimes(GetCurrentProcess(), &mut created, exit, kernel, user) }.unwrap();
        let ticks = (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime);
        let created = Duration::from_nanos(ticks * 100);
        let now = SystemTime::UNIX_EPOCH.elapsed().unwrap() + WINDOWS_TO_UNIX;
        (now - created).as_secs_f64() * 1000.0
    };
    let (app, folder) = open("start", &shell);
    let window = since_start();
    let drawn = until(&app, |screen| screen.contains('>'));
    let ago = drawn.elapsed().as_secs_f64() * 1000.0;
    println!("\nstart={window} {}", since_start() - ago);
    close(&app, &folder);
}

#[test]
#[ignore = "measures"]
fn key_to_screen() {
    let (app, folder) = open("key", "cmd.exe /k prompt $G");
    until(&app, |screen| screen.contains('>'));
    let mut times = Vec::new();
    for count in 1..=60 {
        // Not in step with the display.
        let pause = Instant::now();
        while pause.elapsed() < Duration::from_millis(40 + count as u64 * 7 % 16) {
            app.step(Some(Duration::from_millis(1)));
        }
        let started = Instant::now();
        press(&app, VK_X);
        let drawn = until(&app, |screen| screen.matches('x').count() == count);
        times.push((drawn - started).as_secs_f64() * 1000.0);
    }
    report("key to presented frame, with the echo of cmd.exe", times);
    close(&app, &folder);
}

#[test]
#[ignore = "measures"]
fn much_text() {
    let text = env::temp_dir().join(format!("moa-much-{}.txt", std::process::id()));
    // The programs inside inherit it.
    unsafe { env::set_var("MOA_MEASURE_TEXT", &text) };
    let exe = env::current_exe().unwrap();
    let blocks = format!(
        "\"{}\" write_blocks --exact --ignored --nocapture",
        exe.display()
    );
    // One console call for each line, which the console takes its time for.
    let lines = format!(
        "cmd.exe /c type \"{}\" & echo finished & pause",
        text.display()
    );
    for (megabytes, how, command) in [(50, "blocks", blocks), (2, "lines", lines)] {
        let line = "The quick brown fox jumps over the lazy dog, 0123456789\r\n";
        fs::write(&text, line.repeat(megabytes * 1_000_000 / line.len())).unwrap();
        let (mut window, mut bare) = (Vec::new(), Vec::new());
        for _ in 0..5 {
            let started = Instant::now();
            let (app, folder) = open("text", &command);
            let drawn = until(&app, |screen| screen.contains("finished"));
            window.push((drawn - started).as_secs_f64() * 1000.0);
            close(&app, &folder);
            bare.push(without_a_window(&command).as_secs_f64() * 1000.0);
        }
        report(&format!("{megabytes} MB in {how}"), window);
        report(&format!("{megabytes} MB in {how}, no window"), bare);
    }
    fs::remove_file(text).unwrap();
}

fn without_a_window(command: &str) -> Duration {
    let started = Instant::now();
    let options = SpawnOptions {
        command: Some(command.into()),
        scrollback_lines: 10_000,
        ..SpawnOptions::default()
    };
    let size = GridSize {
        cols: 112,
        rows: 31,
        cell_width: 9,
        cell_height: 19,
    };
    let (wake, wakes) = channel();
    let mut session = Session::spawn(&options, size, &theme::dark(), move || {
        let _ = wake.send(());
    })
    .unwrap();
    loop {
        while session.pump(Duration::from_millis(5)).more {}
        if text(session.frame()).contains("finished") {
            return started.elapsed();
        }
        wakes.recv_timeout(PATIENCE).unwrap();
    }
}

#[test]
#[ignore = "runs inside much_text"]
fn write_blocks() {
    let Ok(text) = env::var("MOA_MEASURE_TEXT") else {
        return;
    };
    let mut out = std::io::stdout().lock();
    for block in fs::read(text).unwrap().chunks(64 * 1024) {
        out.write_all(block).unwrap();
    }
    out.write_all(b"finished\r\n").unwrap();
    out.flush().unwrap();
    let _ = std::io::stdin().read_line(&mut String::new());
}
