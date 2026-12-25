//! New versions of moa. winget knows about them and installs them, so moa only asks winget.

use std::{
    env, fs, io,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{self, Command, Stdio},
    time::{Duration, SystemTime},
};
use windows::Win32::System::Threading::{CREATE_NEW_CONSOLE, CREATE_NO_WINDOW};

const PACKAGE: &str = "Potato-Y.moa";
const DAY: Duration = Duration::from_secs(24 * 60 * 60);
/// Its age is the time since the last look, for all windows together.
const STAMP: &str = "update-check";

/// Whether the installer put this moa here. winget cannot replace any other.
pub fn is_installed() -> bool {
    env::current_exe().is_ok_and(|program| program.with_file_name("unins000.exe").is_file())
}

/// True once a day, for the first window that asks.
pub fn is_due(config_dir: &Path) -> bool {
    let stamp = config_dir.join(STAMP);
    let age = fs::metadata(&stamp)
        .and_then(|data| data.modified())
        .ok()
        // A time in the future has no age. It comes from a clock that was wrong.
        .and_then(|time| time.elapsed().ok());
    if age.is_some_and(|age| age < DAY) {
        return false;
    }
    // Windows keeps the time of an empty file that is written again, so this sets it. Without the
    // stamp every window would ask winget every time.
    fs::create_dir_all(config_dir)
        .and_then(|()| fs::File::create(stamp))
        .and_then(|stamp| stamp.set_modified(SystemTime::now()))
        .is_ok()
}

/// The newer version that winget offers. Takes some seconds.
pub fn newer() -> Option<String> {
    let output = Command::new("winget")
        .args(["list", "--id", PACKAGE, "--exact", "--source", "winget"])
        .args(["--upgrade-available", "--disable-interactivity"])
        .stdin(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW.0)
        .output()
        .ok()?;
    offered(&String::from_utf8_lossy(&output.stdout))
}

/// Finds the version in the table that winget prints: name, id, installed version, new version.
/// The words around it depend on the language of Windows.
fn offered(table: &str) -> Option<String> {
    table.lines().find_map(|line| {
        let mut words = line.split_whitespace().skip_while(|word| *word != PACKAGE);
        words.next()?;
        let is_version = |word: &&str| word.starts_with(|first: char| first.is_ascii_digit());
        let versions: Vec<_> = words.filter(is_version).collect();
        match versions[..] {
            [_, new] => Some(new.into()),
            _ => None,
        }
    })
}

/// Opens a console that waits for this moa to end, lets winget install the new version, and opens
/// moa again. It stays open for people to read when something went wrong.
pub fn start(config_dir: &Path) -> io::Result<()> {
    let program = env::current_exe()?;
    let script = format!(
        "Wait-Process -Id {} -ErrorAction Ignore; \
         winget upgrade --id {PACKAGE} --exact --source winget; \
         if ($LASTEXITCODE) {{ pause }}; \
         & {} {}",
        process::id(),
        quoted(&program),
        arguments(config_dir),
    );
    Command::new("powershell.exe")
        .args(["-NoLogo", "-NoProfile", "-Command", &script])
        .creation_flags(CREATE_NEW_CONSOLE.0)
        .spawn()?;
    Ok(())
}

/// What PowerShell starts moa with, so that it uses the same folder again.
fn arguments(config_dir: &Path) -> String {
    // PowerShell puts a path with a space in quotes, and a backslash at its end would escape the
    // last one.
    let folder: PathBuf = config_dir.components().collect();
    format!("--config-dir {}", quoted(&folder))
}

/// For PowerShell, which also takes the curly quotes for quotes.
fn quoted(path: &Path) -> String {
    let mut text = String::from("'");
    for char in path.to_string_lossy().chars() {
        if matches!(char, '\'' | '‘' | '’' | '‚' | '‛') {
            text.push(char);
        }
        text.push(char);
    }
    text + "'"
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Args;

    #[test]
    fn the_new_version_is_read_from_what_winget_prints() {
        let english = "Name Id           Version Available\r\n\
                       -----------------------------------\r\n\
                       moa  Potato-Y.moa 0.1.0   0.2.0\r\n\
                       1 upgrades available.\r\n";
        assert_eq!(offered(english).as_deref(), Some("0.2.0"));
        let korean = "\r   - \r이름 장치 ID      버전  사용 가능 원본\r\n\
                      moa  Potato-Y.moa 0.1.0 0.10.0    winget\r\n";
        assert_eq!(offered(korean).as_deref(), Some("0.10.0"));
        let less = "moa  Potato-Y.moa < 0.1.0 0.2.0\r\n";
        assert_eq!(offered(less).as_deref(), Some("0.2.0"));
    }

    #[test]
    fn no_newer_version_means_no_offer() {
        for table in [
            "",
            "No installed package found matching input criteria.\r\n",
            "moa  Potato-Y.moa 0.2.0\r\n",
            "moa  Potato-Y.moa.Preview 0.1.0 0.2.0\r\n",
        ] {
            assert_eq!(offered(table), None, "{table}");
        }
    }

    #[test]
    fn only_the_first_window_of_a_day_looks() {
        let folder = env::temp_dir().join(format!("moa-update-{}", process::id()));
        let _ = fs::remove_dir_all(&folder);
        assert!(is_due(&folder));
        assert!(!is_due(&folder));
        let stamp = fs::File::options()
            .write(true)
            .open(folder.join(STAMP))
            .unwrap();
        for time in [SystemTime::now() - DAY, SystemTime::now() + DAY] {
            stamp.set_modified(time).unwrap();
            assert!(is_due(&folder), "{time:?}");
            assert!(!is_due(&folder), "{time:?}");
        }
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn powershell_gets_the_path_back() {
        let path = Path::new(r"C:\it's ‘here’ $HOME `x\moa.exe");
        let output = Command::new("powershell.exe")
            .args(["-NoProfile", "-Command"])
            .arg(format!("[int[]][char[]]{} -join ' '", quoted(path)))
            .output()
            .unwrap();
        let expected: Vec<_> = path
            .to_str()
            .unwrap()
            .encode_utf16()
            .map(|unit| unit.to_string())
            .collect();
        let output = String::from_utf8(output.stdout).unwrap();
        assert_eq!(output.trim(), expected.join(" "));
    }

    #[test]
    fn moa_opens_again_with_the_same_folder() {
        for (folder, expected) in [
            (r"C:\my conf\", r"C:\my conf"),
            (r"C:\my conf", r"C:\my conf"),
            (r"C:\conf\", r"C:\conf"),
            (r"C:\", r"C:\"),
        ] {
            let script = format!(
                "& {} app::update::tests::child --exact --ignored --nocapture '--' {}",
                quoted(&env::current_exe().unwrap()),
                arguments(Path::new(folder)),
            );
            let output = Command::new("powershell.exe")
                .args(["-NoProfile", "-Command", &script])
                .output()
                .unwrap();
            let output = String::from_utf8(output.stdout).unwrap();
            let expected = Args {
                config_dir: Some(expected.into()),
                ..Default::default()
            };
            assert!(output.contains(&format!("{expected:?}")), "{output}");
        }
    }

    /// Prints what moa would make of its arguments.
    #[test]
    #[ignore = "runs inside another test"]
    fn child() {
        let args = env::args().skip_while(|arg| arg != "--config-dir");
        println!("{:?}", Args::parse(args, false));
    }
}
