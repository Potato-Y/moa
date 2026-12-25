//! Finds themes by a part of their name.

use super::ThemeEntry;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

/// What was typed, in lower case. Empty finds everything.
#[derive(Default)]
pub struct Search(pub String);

impl Search {
    /// False for a key that changes nothing.
    pub fn key(&mut self, key: VIRTUAL_KEY) -> bool {
        if key == VK_BACK {
            return self.0.pop().is_some();
        }
        let typed = character(key);
        self.0.extend(typed);
        typed.is_some()
    }

    pub fn finds(&self, entry: &ThemeEntry) -> bool {
        entry.theme.name.to_lowercase().contains(&self.0)
    }
}

/// Shift is ignored, since names are found in any case.
fn character(key: VIRTUAL_KEY) -> Option<char> {
    const PAD_0: u8 = VK_NUMPAD0.0 as u8;
    const PAD_9: u8 = VK_NUMPAD9.0 as u8;
    match key {
        VK_SPACE => return Some(' '),
        VK_OEM_MINUS | VK_SUBTRACT => return Some('-'),
        _ => {}
    }
    match u8::try_from(key.0).ok()? {
        // Letters and digits are their own key codes.
        code @ (b'0'..=b'9' | b'A'..=b'Z') => Some(code.to_ascii_lowercase().into()),
        code @ PAD_0..=PAD_9 => Some((code - PAD_0 + b'0').into()),
        _ => None,
    }
}
