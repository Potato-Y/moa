//! Native menus and dialogs. Each runs a message loop of its own until it closes.

use crate::ui::strings::strings;
use std::path::PathBuf;
use windows::{
    Win32::{
        Foundation::{E_NOTIMPL, HWND},
        System::{
            Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree},
            LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
        },
        UI::{
            Controls::{
                TASKDIALOG_BUTTON, TASKDIALOGCONFIG, TDF_ALLOW_DIALOG_CANCELLATION,
                TDF_POSITION_RELATIVE_TO_WINDOW, TDF_SIZE_TO_CONTENT,
            },
            Shell::{
                FILEOPENDIALOGOPTIONS, FOS_ALLOWMULTISELECT, FOS_FILEMUSTEXIST,
                FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog,
                SIGDN_FILESYSPATH,
            },
            WindowsAndMessaging::{
                AppendMenuW, CreatePopupMenu, DestroyMenu, IDCANCEL, IDOK, MB_DEFBUTTON2,
                MB_ICONERROR, MB_ICONWARNING, MB_OKCANCEL, MB_SETFOREGROUND, MESSAGEBOX_RESULT,
                MF_GRAYED, MF_SEPARATOR, MF_STRING, MessageBoxW, TPM_RETURNCMD, TPM_RIGHTALIGN,
                TPM_RIGHTBUTTON, TrackPopupMenuEx,
            },
        },
    },
    core::{BOOL, HRESULT, HSTRING, PCWSTR, Result, s, w},
};

pub enum MenuItem<T> {
    Choice {
        value: T,
        label: String,
        shortcut: String,
        enabled: bool,
    },
    Separator,
}

/// `at` is on the screen.
pub fn menu<T: Copy>(
    window: HWND,
    at: (i32, i32),
    align_right: bool,
    items: &[MenuItem<T>],
) -> Option<T> {
    unsafe {
        let menu = CreatePopupMenu().ok()?;
        for (index, item) in items.iter().enumerate() {
            let _ = match item {
                MenuItem::Separator => AppendMenuW(menu, MF_SEPARATOR, 0, None),
                MenuItem::Choice {
                    label,
                    shortcut,
                    enabled,
                    ..
                } => {
                    // A lone ampersand would underline the letter after it.
                    let text = format!("{}\t{shortcut}", label.replace('&', "&&"));
                    let state = if *enabled { MF_STRING } else { MF_GRAYED };
                    AppendMenuW(menu, state, index + 1, &HSTRING::from(text.trim_end()))
                }
            };
        }
        let mut flags = TPM_RETURNCMD | TPM_RIGHTBUTTON;
        if align_right {
            flags |= TPM_RIGHTALIGN;
        }
        let chosen = TrackPopupMenuEx(menu, flags.0, at.0, at.1, window, None).0;
        let _ = DestroyMenu(menu);
        match items.get(usize::try_from(chosen).ok()?.checked_sub(1)?)? {
            MenuItem::Choice { value, .. } => Some(*value),
            MenuItem::Separator => None,
        }
    }
}

/// True if people chose `accept`. Enter presses the `default` button.
pub fn confirm(
    window: HWND,
    question: &str,
    detail: &str,
    accept: &str,
    cancel: &str,
    default: MESSAGEBOX_RESULT,
) -> bool {
    let plain = HSTRING::from(format!("{question}\n\n{detail}"));
    let [question, detail, accept, cancel] = [question, detail, accept, cancel].map(HSTRING::from);
    let buttons = [(IDOK, &accept), (IDCANCEL, &cancel)].map(|(id, text)| TASKDIALOG_BUTTON {
        nButtonID: id.0,
        pszButtonText: PCWSTR(text.as_ptr()),
    });
    let config = TASKDIALOGCONFIG {
        cbSize: size_of::<TASKDIALOGCONFIG>() as u32,
        hwndParent: window,
        dwFlags: TDF_ALLOW_DIALOG_CANCELLATION
            | TDF_POSITION_RELATIVE_TO_WINDOW
            | TDF_SIZE_TO_CONTENT,
        pszWindowTitle: w!("moa"),
        pszMainInstruction: PCWSTR(question.as_ptr()),
        pszContent: PCWSTR(detail.as_ptr()),
        cButtons: buttons.len() as u32,
        pButtons: buttons.as_ptr(),
        nDefaultButton: default.0,
        ..Default::default()
    };
    let mut chosen = 0;
    if task_dialog(&config, &mut chosen).is_ok() {
        return chosen == IDOK.0;
    }
    let mut style = MB_OKCANCEL | MB_ICONWARNING;
    if default == IDCANCEL {
        style |= MB_DEFBUTTON2;
    }
    unsafe { MessageBoxW(Some(window), &plain, w!("moa"), style) == IDOK }
}

/// Only version 6 of the common controls has it, which a program gets by its manifest. Linking to
/// it would keep every test program, which has none, from starting.
fn task_dialog(config: &TASKDIALOGCONFIG, chosen: &mut i32) -> Result<()> {
    type TaskDialogIndirect = unsafe extern "system" fn(
        *const TASKDIALOGCONFIG,
        *mut i32,
        *mut i32,
        *mut BOOL,
    ) -> HRESULT;
    unsafe {
        let module = LoadLibraryExW(w!("comctl32.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32)?;
        let show = GetProcAddress(module, s!("TaskDialogIndirect")).ok_or(E_NOTIMPL)?;
        let show: TaskDialogIndirect = std::mem::transmute(show);
        show(config, chosen, std::ptr::null_mut(), std::ptr::null_mut()).ok()
    }
}

pub fn pick_files(window: HWND, title: &str) -> Vec<PathBuf> {
    pick(window, title, FOS_ALLOWMULTISELECT | FOS_FILEMUSTEXIST).unwrap_or_default()
}

pub fn pick_folder(window: HWND, title: &str) -> Option<PathBuf> {
    pick(window, title, FOS_PICKFOLDERS).ok()?.pop()
}

/// Shows every kind of file, because browsers save themes under odd extensions. Closing the
/// dialog without a choice is an error.
fn pick(window: HWND, title: &str, options: FILEOPENDIALOGOPTIONS) -> Result<Vec<PathBuf>> {
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        dialog.SetOptions(options | FOS_FORCEFILESYSTEM)?;
        dialog.SetTitle(&HSTRING::from(title))?;
        dialog.Show(Some(window))?;
        let items = dialog.GetResults()?;
        (0..items.GetCount()?)
            .map(|index| {
                let name = items.GetItemAt(index)?.GetDisplayName(SIGDN_FILESYSPATH)?;
                let path = name.to_hstring().to_os_string().into();
                CoTaskMemFree(Some(name.0.cast()));
                Ok(path)
            })
            .collect()
    }
}

/// For when there is no window to show it in. It has a thread of its own, because messages must
/// not reach a window procedure that has just failed.
pub fn last_words(crashed: bool, korean: bool, reason: &str) {
    let strings = strings(korean);
    let heading = if crashed {
        strings.crashed
    } else {
        strings.start_failed
    };
    let text = HSTRING::from(format!("{heading}\n\n{reason}"));
    let show = move || unsafe {
        MessageBoxW(None, &text, w!("moa"), MB_ICONERROR | MB_SETFOREGROUND);
    };
    let _ = std::thread::spawn(show).join();
}
