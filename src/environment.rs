//! The variables of moa's own process, which Windows fills only once, when moa starts.

use std::{
    env,
    ffi::{OsStr, OsString, c_void},
    os::windows::{
        ffi::OsStringExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::PathBuf,
    ptr,
    sync::Mutex,
};
use windows::{
    Win32::{
        Foundation::HANDLE,
        Security::{TOKEN_DUPLICATE, TOKEN_QUERY},
        System::{
            Environment::{CreateEnvironmentBlock, DestroyEnvironmentBlock},
            Threading::{GetCurrentProcess, OpenProcessToken},
        },
    },
    core::{PCWSTR, Result},
};

type Variable = (OsString, OsString);

/// Brings them up to date with what Windows gives to new programs now. What moa got from the
/// program that started it stays.
pub fn refresh() {
    static SEEN: Mutex<Option<Vec<Variable>>> = Mutex::new(None);
    let mut seen = SEEN.lock().unwrap();
    // The old variables are good enough to start a program.
    let Ok(now) = windows_variables() else {
        return;
    };
    let own: Vec<_> = env::vars_os().collect();
    for (name, value) in changes(&own, seen.as_ref().unwrap_or(&now), &now) {
        // Other threads may read them meanwhile, which only Windows allows.
        match value {
            Some(value) => unsafe { env::set_var(name, value) },
            None => unsafe { env::remove_var(name) },
        }
    }
    *seen = Some(now);
}

/// The variables to set, and with `None` the ones to remove. `seen` is what Windows had the last
/// time.
fn changes(
    own: &[Variable],
    seen: &[Variable],
    now: &[Variable],
) -> Vec<(OsString, Option<OsString>)> {
    let gone = seen.iter().filter(|(name, _)| find(now, name).is_none());
    now.iter()
        .chain(gone)
        .filter_map(|(name, _)| {
            let (mine, before, latest) = (find(own, name), find(seen, name), find(now, name));
            let next = if name.eq_ignore_ascii_case("PATH") {
                let [mine, before, latest] = [mine, before, latest].map(Option::unwrap_or_default);
                Some(merge_path(mine, before, latest))
            } else if mine == before {
                latest.map(OsStr::to_owned)
            } else {
                return None;
            };
            (next.as_deref() != mine).then(|| (name.clone(), next))
        })
        .collect()
}

fn find<'a>(variables: &'a [Variable], name: &OsStr) -> Option<&'a OsStr> {
    let mut variables = variables.iter();
    let (_, value) = variables.find(|(other, _)| other.eq_ignore_ascii_case(name))?;
    Some(value)
}

/// `now`, after the folders in `own` that did not come from Windows.
fn merge_path(own: &OsStr, seen: &OsStr, now: &OsStr) -> OsString {
    // Paths are equal with and without a backslash at the end, which Git Bash takes away.
    let lower = |folder: &PathBuf| PathBuf::from(folder.as_os_str().to_ascii_lowercase());
    let known: Vec<_> = env::split_paths(seen)
        .chain(env::split_paths(now))
        .map(|folder| lower(&folder))
        .collect();
    let added = env::split_paths(own)
        .filter(|folder| !folder.as_os_str().is_empty() && !known.contains(&lower(folder)));
    let mut path = env::join_paths(added).expect("split_paths leaves no quotes");
    if !path.is_empty() {
        path.push(";");
    }
    path.push(now);
    path
}

fn windows_variables() -> Result<Vec<Variable>> {
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_QUERY | TOKEN_DUPLICATE,
            &mut token,
        )?;
        let token = OwnedHandle::from_raw_handle(token.0);
        let mut block: *mut c_void = ptr::null_mut();
        CreateEnvironmentBlock(&mut block, Some(HANDLE(token.as_raw_handle())), false)?;
        let variables = parse(block.cast());
        let _ = DestroyEnvironmentBlock(block);
        Ok(variables)
    }
}

/// Reads `name=value` texts up to an empty one.
unsafe fn parse(mut block: *const u16) -> Vec<Variable> {
    let mut variables = Vec::new();
    loop {
        let start = PCWSTR(block);
        let text = unsafe { start.as_wide() };
        if text.is_empty() {
            return variables;
        }
        block = unsafe { block.add(text.len() + 1) };
        let equals = text.iter().position(|unit| *unit == u16::from(b'='));
        // `set_var` panics without a name.
        if let Some(equals @ 1..) = equals {
            let part = OsString::from_wide;
            variables.push((part(&text[..equals]), part(&text[equals + 1..])));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn variables(list: &[(&str, &str)]) -> Vec<Variable> {
        let variables = list.iter();
        variables
            .map(|(name, value)| (name.into(), value.into()))
            .collect()
    }

    fn path(own: &str, seen: &str, now: &str) -> String {
        let [own, seen, now] = [own, seen, now].map(|path| variables(&[("Path", path)]));
        match &changes(&own, &seen, &now)[..] {
            [] => own[0].1.to_str().unwrap().into(),
            [(_, Some(path))] => path.to_str().unwrap().into(),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn path_follows_windows() {
        let seen = r"C:\Windows;C:\old\;C:\tools";
        let now = r"C:\tools\;C:\new;C:\Windows;";
        assert_eq!(path(seen, seen, now), now);
        assert_eq!(path(r"c:\windows;C:\OLD;;C:\tools;", seen, now), now);
        assert_eq!(path(seen, seen, seen), seen);
    }

    #[test]
    fn path_keeps_the_folders_of_the_starting_shell_in_front() {
        let own = r#"C:\venv;C:\Windows;"C:\a;b";C:\old"#;
        let kept = path(own, r"C:\Windows;C:\old", r"C:\new;C:\Windows");
        assert_eq!(kept, r#"C:\venv;"C:\a;b";C:\new;C:\Windows"#);
        let again = path(&kept, r"C:\new;C:\Windows", r"C:\Windows");
        assert_eq!(again, r#"C:\venv;"C:\a;b";C:\Windows"#);
    }

    #[test]
    fn a_moa_started_with_an_old_path_gets_the_latest() {
        let now = r"C:\Windows;C:\new";
        assert_eq!(path(r"C:\Windows", now, now), now);
    }

    #[test]
    fn other_variables_follow_windows_unless_given_on_purpose() {
        let own = [
            ("CHANGED", "1"),
            ("Removed", "1"),
            ("Same", "1"),
            ("Given", "mine"),
            ("GivenAndRemoved", "mine"),
            ("Unknown", "mine"),
        ];
        let seen = [
            ("Changed", "1"),
            ("Removed", "1"),
            ("Same", "1"),
            ("Given", "1"),
            ("GivenAndRemoved", "1"),
            ("TakenAway", "1"),
        ];
        let now = [
            ("Changed", "2"),
            ("New", "1"),
            ("Same", "1"),
            ("Given", "2"),
            ("TakenAway", "2"),
        ];
        let changes = changes(&variables(&own), &variables(&seen), &variables(&now));
        let expected = [
            ("Changed", Some("2")),
            ("New", Some("1")),
            ("Removed", None),
        ];
        let expected = expected.map(|(name, value)| (name.into(), value.map(OsString::from)));
        assert_eq!(changes, expected);
    }
}
