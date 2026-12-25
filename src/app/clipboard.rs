use std::{path::PathBuf, thread, time::Duration};
use windows::{
    Win32::{
        Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND},
        System::{
            DataExchange::{
                CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable,
                OpenClipboard, SetClipboardData,
            },
            Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock},
            Ole::{CF_HDROP, CF_UNICODETEXT},
        },
        UI::Shell::{DragQueryFileW, HDROP},
    },
    core::Result,
};

struct Open;

impl Open {
    fn new(window: HWND) -> Result<Self> {
        // Another program holds it for a moment after every copy.
        for _ in 0..20 {
            if unsafe { OpenClipboard(Some(window)) }.is_ok() {
                return Ok(Self);
            }
            thread::sleep(Duration::from_millis(10));
        }
        unsafe { OpenClipboard(Some(window)) }.map(|()| Self)
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        let _ = unsafe { CloseClipboard() };
    }
}

pub fn has_text() -> bool {
    [CF_UNICODETEXT, CF_HDROP]
        .iter()
        .any(|format| unsafe { IsClipboardFormatAvailable(format.0.into()) }.is_ok())
}

/// The text, or the quoted paths of files copied in Explorer.
pub fn read(window: HWND) -> Result<Option<String>> {
    let _open = Open::new(window)?;
    unsafe {
        if let Ok(data) = GetClipboardData(CF_UNICODETEXT.0.into()) {
            let memory = HGLOBAL(data.0);
            let start = GlobalLock(memory).cast::<u16>();
            if start.is_null() {
                return Ok(None);
            }
            let units = std::slice::from_raw_parts(start, GlobalSize(memory) / 2);
            let text = units.split(|unit| *unit == 0).next().unwrap_or_default();
            let text = String::from_utf16_lossy(text);
            let _ = GlobalUnlock(memory);
            return Ok(Some(text));
        }
        let files = GetClipboardData(CF_HDROP.0.into());
        Ok(files.ok().map(|data| quoted(&files_in(HDROP(data.0)))))
    }
}

/// Empty text clears the clipboard.
pub fn write(window: HWND, text: &str) -> Result<()> {
    let _open = Open::new(window)?;
    unsafe {
        EmptyClipboard()?;
        if text.is_empty() {
            return Ok(());
        }
        let units: Vec<u16> = text.encode_utf16().chain([0]).collect();
        let memory = GlobalAlloc(GMEM_MOVEABLE, size_of_val(&units[..]))?;
        let start = GlobalLock(memory).cast::<u16>();
        start.copy_from_nonoverlapping(units.as_ptr(), units.len());
        let _ = GlobalUnlock(memory);
        // The clipboard owns the memory from here on, unless this fails.
        SetClipboardData(CF_UNICODETEXT.0.into(), Some(HANDLE(memory.0)))
            .map(drop)
            .inspect_err(|_| {
                let _ = GlobalFree(Some(memory));
            })
    }
}

pub fn files_in(drop: HDROP) -> Vec<PathBuf> {
    const COUNT: u32 = u32::MAX;
    unsafe {
        (0..DragQueryFileW(drop, COUNT, None))
            .map(|index| {
                let mut path = vec![0; DragQueryFileW(drop, index, None) as usize + 1];
                let len = DragQueryFileW(drop, index, Some(&mut path)) as usize;
                String::from_utf16_lossy(&path[..len]).into()
            })
            .collect()
    }
}

/// Paths the way a shell reads them.
pub fn quoted(files: &[PathBuf]) -> String {
    let quoted = |file: &PathBuf| {
        let path = file.display().to_string();
        // PowerShell and Bash replace these inside double quotes, and cmd.exe knows no others.
        if path.contains(['$', '`']) {
            format!("'{}'", path.replace('\'', "''"))
        } else {
            format!("\"{path}\"")
        }
    };
    let paths: Vec<String> = files.iter().map(quoted).collect();
    paths.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_quoted_for_a_shell() {
        let files = [r"C:\a b\it's.txt", r"C:\it's $HOME.txt"].map(PathBuf::from);
        let expected = r#""C:\a b\it's.txt" 'C:\it''s $HOME.txt'"#;
        assert_eq!(quoted(&files), expected);
    }
}
