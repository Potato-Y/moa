//! A program running in a pseudoconsole, and the threads that move its bytes.
//!
//! The program can stall either direction for as long as it likes, so each direction has a thread
//! of its own, and so does closing, which waits for the program's last output.

use crate::vt;
use std::{
    collections::BTreeMap,
    env,
    ffi::{OsStr, OsString, c_void},
    fs::File,
    io::{self, Read, Write},
    mem,
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, Once, OnceLock,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, Sender, channel, sync_channel},
    },
    thread::{self, JoinHandle},
    time::Duration,
};
use windows::{
    Win32::{
        Foundation::{HANDLE, HMODULE, WAIT_TIMEOUT},
        System::{
            Console::{COORD, HPCON, SetConsoleCtrlHandler},
            Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
                TH32CS_SNAPPROCESS,
            },
            LibraryLoader::{
                GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LOAD_WITH_ALTERED_SEARCH_PATH,
                LoadLibraryExW,
            },
            Pipes::CreatePipe,
            Threading::{
                CREATE_UNICODE_ENVIRONMENT, CreateEventW, CreateProcessW,
                DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess,
                INFINITE, InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST,
                OpenProcess, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, PROCESS_INFORMATION,
                PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
                STARTF_USESTDHANDLES, STARTUPINFOEXW, SetEvent, TerminateProcess,
                UpdateProcThreadAttribute, WaitForMultipleObjects, WaitForSingleObject,
            },
        },
    },
    core::{HRESULT, HSTRING, PCSTR, PCWSTR, PWSTR, s},
};

const CHUNK_BYTES: usize = 64 * 1024;
/// How long a program may take to save its things once its console closes.
const GRACE: Duration = Duration::from_secs(2);
/// How many chunks wait for the terminal before the program has to.
const QUEUED_CHUNKS: usize = 16;

/// What other terminals, and a herdr that moa itself was started from, tell the programs inside
/// them. A program that sees these takes moa for something it is not.
const FOREIGN_VARIABLES: [&str; 11] = [
    "WT_SESSION",
    "WT_PROFILE_ID",
    "KITTY_WINDOW_ID",
    "HERDR_ENV",
    "HERDR_WORKSPACE_ID",
    "HERDR_TAB_ID",
    "HERDR_PANE_ID",
    "HERDR_PANE_RUNTIME_ID",
    "HERDR_SOCKET_PATH",
    "HERDR_CLIENT_SOCKET_PATH",
    "HERDR_BIN_PATH",
];
const FOREIGN_PREFIXES: [&str; 2] = ["WEZTERM_", "ALACRITTY_"];

/// Tells programs that moa shows images when a multiplexer like herdr hides `TERM_PROGRAM` from
/// them. It hands these on. A value the person set wins.
const IMAGE_VARIABLES: [(&str, &str); 3] = [
    // Claude Code.
    ("CLAUDE_CODE_FORCE_TERMINAL_IMAGES", "1"),
    // agy.
    ("AGY_CLI_GRAPHICS", "kitty"),
    // Codex on Windows has no switch of its own. It only looks whether this one exists.
    // WEZTERM_EXECUTABLE would make other programs use the protocol of WezTerm.
    ("WEZTERM_VERSION", "moa"),
];

#[derive(Clone, Debug, Default)]
pub struct SpawnOptions {
    /// A command line. `None` starts PowerShell.
    pub command: Option<String>,
    pub cwd: Option<PathBuf>,
    /// Added to the environment moa runs in.
    pub env: Vec<(String, String)>,
    pub scrollback_lines: u32,
}

pub struct Pty {
    shared: Arc<Shared>,
    closing: Option<JoinHandle<()>>,
    process_id: u32,
}

struct Shared {
    process: OwnedHandle,
    close: OwnedHandle,
    /// Gone once the closing thread took it.
    console: Mutex<Option<HPCON>>,
}

/// Both ends of the byte streams. Input messages are written whole and in order. Output ends with
/// a disconnect once the program is gone and its last bytes are in.
pub struct Streams {
    pub input: Sender<Vec<u8>>,
    pub output: Receiver<Vec<u8>>,
    /// Set while a wake is under way. Clear it before reading `output`.
    pub woken: Arc<AtomicBool>,
}

impl Pty {
    /// `wake` runs on another thread when `output` has something to read.
    pub fn spawn(
        options: &SpawnOptions,
        cols: u16,
        rows: u16,
        wake: impl Fn() + Send + 'static,
    ) -> io::Result<(Self, Streams)> {
        let (console_input, input) = pipe()?;
        let (output, console_output) = pipe()?;
        let close =
            unsafe { OwnedHandle::from_raw_handle(CreateEventW(None, true, false, None)?.0) };
        let console = create_console(cols, rows, &console_input, &console_output)?;
        // The console has its own copies. Ours would keep the output open after it is gone.
        drop((console_input, console_output));
        let (process, process_id) = match start(options, console) {
            Ok(started) => started,
            Err(error) => {
                thread::spawn(move || close_console(console));
                return Err(error);
            }
        };

        let shared = Arc::new(Shared {
            process,
            close,
            console: Mutex::new(Some(console)),
        });
        let (input_sender, input_queue) = channel();
        let (output_sender, output_queue) = sync_channel(QUEUED_CHUNKS);
        let woken = Arc::new(AtomicBool::new(false));

        let closing = thread::spawn({
            let shared = shared.clone();
            move || close_when_done(&shared)
        });
        thread::spawn(move || write_input(input, input_queue));
        thread::spawn({
            let woken = woken.clone();
            move || {
                read_output(output, |chunk| {
                    let sent = output_sender.send(chunk).is_ok();
                    if sent && !woken.swap(true, Ordering::AcqRel) {
                        wake();
                    }
                });
                drop(output_sender);
                wake();
            }
        });
        let streams = Streams {
            input: input_sender,
            output: output_queue,
            woken,
        };
        let pty = Self {
            shared,
            closing: Some(closing),
            process_id,
        };
        Ok((pty, streams))
    }

    /// Ends the program. The thread is done once it is gone.
    pub fn close(mut self) -> Option<JoinHandle<()>> {
        self.closing.take()
    }

    pub fn resize(&self, cols: u16, rows: u16) {
        if let Some(console) = *self.shared.console.lock().unwrap() {
            // Fails only when the console is already gone, and the end of its output says that.
            let _ = unsafe { (api().resize)(console, coord(cols, rows)) };
        }
    }

    pub fn exit_code(&self) -> u32 {
        let mut code = 0;
        // Cannot fail for a process handle this owns.
        let _ = unsafe { GetExitCodeProcess(handle(&self.shared.process), &mut code) };
        code
    }

    pub fn has_child_process(&self) -> bool {
        match children(self.process_id)[..] {
            [] => false,
            [only] if is_launcher(self.process_id, only) => !children(only).is_empty(),
            _ => true,
        }
    }
}

fn children(parent: u32) -> Vec<u32> {
    let mut children = Vec::new();
    let Ok(snapshot) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return children;
    };
    let snapshot = unsafe { OwnedHandle::from_raw_handle(snapshot.0) };
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut found = unsafe { Process32FirstW(handle(&snapshot), &mut entry) };
    while found.is_ok() {
        if entry.th32ParentProcessID == parent {
            children.push(entry.th32ProcessID);
        }
        found = unsafe { Process32NextW(handle(&snapshot), &mut entry) };
    }
    children
}

/// True for a program that only starts the real one, which has its name and another folder, like
/// `bin\bash.exe` of Git.
fn is_launcher(process: u32, child: u32) -> bool {
    let (Some(process), Some(child)) = (image(process), image(child)) else {
        return false;
    };
    let same = |a: &OsStr, b: &OsStr| a.eq_ignore_ascii_case(b);
    let names = process.file_name().zip(child.file_name());
    names.is_some_and(|(a, b)| same(a, b)) && !same(process.as_os_str(), child.as_os_str())
}

fn image(process: u32) -> Option<PathBuf> {
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process).ok()?;
        let process = OwnedHandle::from_raw_handle(process.0);
        let mut path = [0; 1024];
        let mut len = path.len() as u32;
        let text = PWSTR(path.as_mut_ptr());
        QueryFullProcessImageNameW(handle(&process), PROCESS_NAME_WIN32, text, &mut len).ok()?;
        Some(OsString::from_wide(&path[..len as usize]).into())
    }
}

impl Drop for Pty {
    fn drop(&mut self) {
        let _ = unsafe { SetEvent(handle(&self.shared.close)) };
    }
}

fn close_when_done(shared: &Shared) {
    let handles = [handle(&shared.process), handle(&shared.close)];
    unsafe { WaitForMultipleObjects(&handles, false, INFINITE) };
    let console = shared.console.lock().unwrap().take();
    if let Some(console) = console {
        close_console(console);
    }
    // A program that was still starting misses the end of its console and would stay forever.
    let process = handle(&shared.process);
    unsafe {
        if WaitForSingleObject(process, GRACE.as_millis() as u32) == WAIT_TIMEOUT {
            let _ = TerminateProcess(process, 1);
        }
    }
}

fn write_input(mut pipe: File, queue: Receiver<Vec<u8>>) {
    for message in queue {
        // Waits for a slow program for as long as it takes. An error means there is no program.
        if pipe.write_all(&message).is_err() {
            return;
        }
    }
}

/// Reads until the console is gone, even if nobody wants the bytes, because a console with a full
/// pipe never gets to its end.
fn read_output(mut pipe: File, mut each: impl FnMut(Vec<u8>)) {
    let mut buffer = vec![0; CHUNK_BYTES];
    while let Ok(len @ 1..) = pipe.read(&mut buffer) {
        each(buffer[..len].to_vec());
    }
}

struct Api {
    /// False for the console in Windows.
    bundled: bool,
    create: unsafe extern "system" fn(COORD, HANDLE, HANDLE, u32, *mut HPCON) -> HRESULT,
    resize: unsafe extern "system" fn(HPCON, COORD) -> HRESULT,
    close: unsafe extern "system" fn(HPCON),
}

/// The pseudoconsole that ships with moa. The one in Windows is the last resort, because it drops
/// images and loses parts of quick input.
fn api() -> &'static Api {
    static API: OnceLock<Api> = OnceLock::new();
    API.get_or_init(|| {
        let mut places: Vec<PathBuf> = env::current_exe()
            .ok()
            .and_then(|exe| Some(exe.parent()?.join("conpty.dll")))
            .into_iter()
            .collect();
        if cfg!(debug_assertions) {
            places.push(concat!(env!("OUT_DIR"), "\\conpty.dll").into());
        }
        let load = |path: &Path, flags, bundled| unsafe {
            LoadLibraryExW(&HSTRING::from(path), None, flags)
                .ok()
                .and_then(|module| find_api(module, bundled))
        };
        places
            .iter()
            // Without its other half, the DLL starts the console in Windows and says nothing.
            .filter(|path| path.with_file_name("OpenConsole.exe").is_file())
            .find_map(|path| load(path, LOAD_WITH_ALTERED_SEARCH_PATH, true))
            .or_else(|| {
                let windows = Path::new("kernel32.dll");
                load(windows, LOAD_LIBRARY_SEARCH_SYSTEM32, false)
            })
            .expect("Windows 10 and later have a pseudoconsole")
    })
}

/// False when `conpty.dll` or `OpenConsole.exe` is missing next to moa.exe. The console in Windows
/// takes over then, which loses parts of quick input and drops images.
pub fn uses_bundled_console() -> bool {
    api().bundled
}

unsafe fn find_api(module: HMODULE, bundled: bool) -> Option<Api> {
    unsafe {
        Some(Api {
            bundled,
            create: mem::transmute::<
                unsafe extern "system" fn() -> isize,
                unsafe extern "system" fn(COORD, HANDLE, HANDLE, u32, *mut HPCON) -> HRESULT,
            >(find(module, s!("CreatePseudoConsole"))?),
            resize: mem::transmute::<
                unsafe extern "system" fn() -> isize,
                unsafe extern "system" fn(HPCON, COORD) -> HRESULT,
            >(find(module, s!("ResizePseudoConsole"))?),
            close: mem::transmute::<
                unsafe extern "system" fn() -> isize,
                unsafe extern "system" fn(HPCON),
            >(find(module, s!("ClosePseudoConsole"))?),
        })
    }
}

unsafe fn find(module: HMODULE, name: PCSTR) -> Option<unsafe extern "system" fn() -> isize> {
    unsafe { GetProcAddress(module, name) }
}

fn create_console(cols: u16, rows: u16, input: &File, output: &File) -> io::Result<HPCON> {
    let mut console = HPCON::default();
    let size = coord(cols, rows);
    let (input, output) = (
        HANDLE(input.as_raw_handle()),
        HANDLE(output.as_raw_handle()),
    );
    unsafe { (api().create)(size, input, output, 0, &mut console) }.ok()?;
    Ok(console)
}

fn close_console(console: HPCON) {
    unsafe { (api().close)(console) };
}

fn start(options: &SpawnOptions, console: HPCON) -> io::Result<(OwnedHandle, u32)> {
    // Ctrl+C is ignored in every program started by one that ignores it, and moa may have been
    // started by such a program.
    static CTRL_C: Once = Once::new();
    CTRL_C.call_once(|| {
        let _ = unsafe { SetConsoleCtrlHandler(None, false) };
    });

    let command = options.command.clone().unwrap_or_else(default_command);
    let mut command = wide(OsStr::new(&command));
    let environment = environment_block(env::vars_os(), &options.env);
    // A remembered folder may be gone by now, which is no reason not to start.
    let cwd = options.cwd.as_ref().filter(|cwd| cwd.is_dir());
    let cwd = cwd.map(|cwd| wide(cwd.as_os_str()));

    let mut attributes_len = 0;
    let mut info = PROCESS_INFORMATION::default();
    unsafe {
        // The first call only asks for the size, and reports that as a failure.
        let _ = InitializeProcThreadAttributeList(None, 1, None, &mut attributes_len);
        let mut attributes = vec![0usize; attributes_len.div_ceil(size_of::<usize>())];
        let attributes = LPPROC_THREAD_ATTRIBUTE_LIST(attributes.as_mut_ptr().cast());
        InitializeProcThreadAttributeList(Some(attributes), 1, None, &mut attributes_len)?;
        let started = UpdateProcThreadAttribute(
            attributes,
            0,
            PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize,
            Some(console.0 as *const c_void),
            size_of::<HPCON>(),
            None,
            None,
        )
        .and_then(|()| {
            let mut startup = STARTUPINFOEXW::default();
            startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
            // Without this, a program inherits moa's own output handles if those are redirected.
            startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
            startup.lpAttributeList = attributes;
            CreateProcessW(
                None,
                Some(PWSTR(command.as_mut_ptr())),
                None,
                None,
                false,
                EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT,
                Some(environment.as_ptr().cast()),
                cwd.as_ref()
                    .map_or(PCWSTR::null(), |cwd| PCWSTR(cwd.as_ptr())),
                &startup.StartupInfo,
                &mut info,
            )
        });
        DeleteProcThreadAttributeList(attributes);
        started?;
        drop(OwnedHandle::from_raw_handle(info.hThread.0));
        let process = OwnedHandle::from_raw_handle(info.hProcess.0);
        Ok((process, info.dwProcessId))
    }
}

fn default_command() -> String {
    let path = env::var_os("PATH").unwrap_or_default();
    ["pwsh.exe", "powershell.exe"]
        .iter()
        .find_map(|name| {
            env::split_paths(&path)
                .filter(|folder| folder.is_absolute())
                .map(|folder| folder.join(name))
                // The Store version is an alias that cannot be opened, only started.
                .find(|file| file.symlink_metadata().is_ok())
        })
        .map_or("powershell.exe -NoLogo".into(), |file| {
            format!("\"{}\" -NoLogo", file.display())
        })
}

fn environment_block(
    inherited: impl Iterator<Item = (OsString, OsString)>,
    added: &[(String, String)],
) -> Vec<u16> {
    let own = [
        ("TERM_PROGRAM", vt::TERM_PROGRAM),
        ("TERM_PROGRAM_VERSION", vt::TERM_PROGRAM_VERSION),
        // For scripts that want to know that they run in moa.
        ("MOA_VERSION", env!("CARGO_PKG_VERSION")),
        ("COLORTERM", "truecolor"),
    ];
    let own = own.map(|(name, value)| (name.into(), value.into()));
    let images = IMAGE_VARIABLES.map(|(name, value)| (name.into(), value.into()));
    let added = added
        .iter()
        .map(|(name, value)| (name.into(), value.into()));
    let foreign = |name: &OsStr| {
        let name = name.to_string_lossy().to_uppercase();
        FOREIGN_VARIABLES.contains(&name.as_str())
            || FOREIGN_PREFIXES
                .iter()
                .any(|prefix| name.starts_with(prefix))
    };
    // Windows ignores case in names and wants the block sorted that way.
    let variables: BTreeMap<OsString, (OsString, OsString)> = images
        .into_iter()
        .chain(inherited.filter(|(name, _)| !foreign(name)))
        .chain(own)
        .chain(added)
        .map(|(name, value)| (name.to_ascii_uppercase(), (name, value)))
        .collect();
    let mut block = Vec::new();
    for (name, value) in variables.into_values() {
        block.extend(name.encode_wide());
        block.push(u16::from(b'='));
        block.extend(wide(&value));
    }
    block.push(0);
    block
}

fn pipe() -> io::Result<(File, File)> {
    let (mut read, mut write) = (HANDLE::default(), HANDLE::default());
    unsafe {
        CreatePipe(&mut read, &mut write, None, CHUNK_BYTES as u32)?;
        Ok((
            File::from_raw_handle(read.0),
            File::from_raw_handle(write.0),
        ))
    }
}

fn coord(cols: u16, rows: u16) -> COORD {
    COORD {
        X: cols as i16,
        Y: rows as i16,
    }
}

fn handle(owned: &OwnedHandle) -> HANDLE {
    HANDLE(owned.as_raw_handle())
}

fn wide(text: &OsStr) -> Vec<u16> {
    text.encode_wide().chain([0]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn environment_names_the_engine_and_no_other_terminal() {
        let inherited = [
            ("wt_session", "x"),
            ("WEZTERM_PANE", "1"),
            ("ALACRITTY_LOG", "x"),
            ("HERDR_ENV", "1"),
            ("HERDR_PANE_ID", "p"),
            ("HERDR_CONFIG_PATH", "keep"),
            ("Term_Program", "other"),
            ("AGY_CLI_GRAPHICS", "off"),
            ("WEZTERM_VERSION", "20260117"),
            ("Path", "C:\\"),
            ("=C:", "C:\\"),
        ];
        let inherited = inherited.map(|(name, value)| (name.into(), value.into()));
        let added = [
            ("PATH".into(), "D:\\".into()),
            ("Added".into(), "한글".into()),
        ];
        let block = environment_block(inherited.into_iter(), &added);
        assert_eq!(
            String::from_utf16(&block).unwrap(),
            format!(
                "=C:=C:\\\0Added=한글\0AGY_CLI_GRAPHICS=off\0CLAUDE_CODE_FORCE_TERMINAL_IMAGES=1\0\
                 COLORTERM=truecolor\0HERDR_CONFIG_PATH=keep\0MOA_VERSION={}\0PATH=D:\\\0\
                 TERM_PROGRAM=ghostty\0TERM_PROGRAM_VERSION=1.4.0\0WEZTERM_VERSION=moa\0\0",
                env!("CARGO_PKG_VERSION")
            )
        );
    }
}
