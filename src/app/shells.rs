//! The shells on this machine, found by looking for their files. Asking the programs themselves
//! could hang.

use crate::ui::ShellEntry;
use std::{env, path::PathBuf};
use windows::{
    Win32::{
        Foundation::ERROR_SUCCESS,
        System::Registry::{
            HKEY, HKEY_CURRENT_USER, KEY_READ, RRF_RT_REG_SZ, RegCloseKey, RegEnumKeyExW,
            RegGetValueW, RegOpenKeyExW,
        },
    },
    core::{HSTRING, PCWSTR, PWSTR, w},
};

pub fn installed() -> Vec<ShellEntry> {
    let folder = |variable: &str| env::var_os(variable).map(PathBuf::from).unwrap_or_default();
    let system = folder("SystemRoot").join("System32");
    let programs = folder("ProgramFiles");
    let local = folder("LOCALAPPDATA");
    let search = env::var_os("PATH").unwrap_or_default();
    let on_path = |name: &str| {
        env::split_paths(&search)
            .filter(|folder| folder.is_absolute())
            .map(|folder| folder.join(name))
            // The Store version is an alias that cannot be opened, only started.
            .find(|file| file.symlink_metadata().is_ok())
    };
    let file = |path: PathBuf| path.is_file().then_some(path);

    let git =
        on_path("git.exe").and_then(|git| Some(git.parent()?.parent()?.join("bin\\bash.exe")));
    let candidates = [
        (
            "PowerShell 7",
            on_path("pwsh.exe").or_else(|| file(programs.join("PowerShell\\7\\pwsh.exe"))),
            " -NoLogo",
        ),
        (
            "Windows PowerShell",
            file(system.join("WindowsPowerShell\\v1.0\\powershell.exe")),
            " -NoLogo",
        ),
        ("Command Prompt", file(system.join("cmd.exe")), ""),
        (
            "Git Bash",
            git.and_then(file)
                .or_else(|| file(programs.join("Git\\bin\\bash.exe")))
                .or_else(|| file(local.join("Programs\\Git\\bin\\bash.exe"))),
            " --login -i",
        ),
    ];
    let mut shells: Vec<ShellEntry> = candidates
        .into_iter()
        .filter_map(|(label, path, arguments)| {
            Some(ShellEntry {
                label: label.into(),
                command: format!("\"{}\"{arguments}", path?.display()),
            })
        })
        .collect();
    if let Some(wsl) = file(system.join("wsl.exe")) {
        shells.extend(distributions().into_iter().map(|name| ShellEntry {
            command: format!("\"{}\" -d \"{name}\"", wsl.display()),
            label: name,
        }));
    }
    shells
}

/// Linux distributions that WSL has registered for this user.
fn distributions() -> Vec<String> {
    let mut names = Vec::new();
    unsafe {
        let mut root = HKEY::default();
        let path = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Lxss");
        if RegOpenKeyExW(HKEY_CURRENT_USER, path, None, KEY_READ, &mut root) != ERROR_SUCCESS {
            return names;
        }
        for index in 0.. {
            let mut id = [0u16; 64];
            let mut len = id.len() as u32;
            let id_buffer = Some(PWSTR(id.as_mut_ptr()));
            if RegEnumKeyExW(root, index, id_buffer, &mut len, None, None, None, None)
                != ERROR_SUCCESS
            {
                break;
            }
            let mut name = [0u16; 256];
            let mut bytes = size_of_val(&name) as u32;
            let found = RegGetValueW(
                root,
                PCWSTR(id.as_ptr()),
                w!("DistributionName"),
                RRF_RT_REG_SZ,
                None,
                Some(name.as_mut_ptr().cast()),
                Some(&mut bytes),
            );
            if found == ERROR_SUCCESS {
                let name = HSTRING::from_wide(name.split(|unit| *unit == 0).next().unwrap());
                // Docker's own distributions have no shell for people.
                if !name.to_string_lossy().starts_with("docker-desktop") {
                    names.push(name.to_string_lossy());
                }
            }
        }
        let _ = RegCloseKey(root);
    }
    names
}
