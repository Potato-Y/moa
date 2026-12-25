//! What a person does, turned into what the program reads.

use super::{Terminal, address, check, encoded, ffi::*, mode};
use crate::model::*;
use std::ffi::c_void;
use windows::Win32::UI::{
    Input::KeyboardAndMouse::{
        MAPVK_VK_TO_CHAR, MAPVK_VK_TO_VSC_EX, MapVirtualKeyW, VK_DECIMAL, VK_NUMPAD0, VK_NUMPAD9,
        VK_PROCESSKEY,
    },
    WindowsAndMessaging::{
        SPI_GETWHEELSCROLLLINES, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
    },
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Paste {
    Sent,
    /// The text could run commands by itself. Ask, then paste again with `allow_unsafe`.
    NeedsConfirmation,
    Empty,
}

impl Terminal {
    /// True if the key meant something to the program. A key press also brings the view back to
    /// the prompt.
    pub fn key(&mut self, input: &KeyInput) -> bool {
        // The input method took this key and will commit text of its own.
        if input.virtual_key == VK_PROCESSKEY.0 {
            return false;
        }
        // A dead key followed by a letter it does not combine with gives two characters at once,
        // which no key event can carry.
        if input.text.chars().nth(1).is_some() {
            self.commit_text(&input.text);
            return true;
        }

        let key = key_code(input);
        let printable = !input.text.contains(|c: char| c.is_ascii_control());
        let text = if printable { input.text.as_str() } else { "" };
        let unicode_char = input.text.encode_utf16().next();
        let win32 = self.sync_key_encoder();
        let mut mods = input.mods.0;
        let mut consumed = 0;
        if !text.is_empty() {
            consumed = mods & Mods::SHIFT;
            // AltGr arrives as Ctrl and Alt together, and only gives text on layouts that use it.
            // Win32 records spell that out. Everywhere else the text is all there is to it.
            if input.mods.has(Mods::CTRL | Mods::ALT) {
                if win32 {
                    consumed |= Mods::CTRL | Mods::ALT;
                } else {
                    mods &= !(Mods::CTRL | Mods::ALT);
                }
            }
        }
        let event = self.key_event;
        unsafe {
            check(ghostty_key_event_set_action(
                event,
                match input.action {
                    KeyAction::Press => GhosttyKeyAction::PRESS,
                    KeyAction::Repeat => GhosttyKeyAction::REPEAT,
                    KeyAction::Release => GhosttyKeyAction::RELEASE,
                },
            ));
            check(ghostty_key_event_set_key(event, key));
            check(ghostty_key_event_set_mods(event, mods));
            check(ghostty_key_event_set_consumed_mods(event, consumed));
            check(ghostty_key_event_set_utf8(event, text.into()));
            check(ghostty_key_event_set_unshifted_codepoint(
                event,
                unshifted(input.virtual_key),
            ));
            check(ghostty_key_event_set_win32(
                event,
                GhosttyKeyEventWin32 {
                    virtual_key: input.virtual_key,
                    scan_code: input.scan_code,
                    extended: input.extended,
                    // Windows reports no character for a release, so let the encoder find it.
                    has_unicode_char: input.action != KeyAction::Release || unicode_char.is_some(),
                    unicode_char: unicode_char.unwrap_or_default(),
                },
            ));
        }
        let sent = self.send_encoded(|buf, len, written| unsafe {
            ghostty_key_encoder_encode(self.key_encoder, event, buf, len, written)
        });
        let modifier = (GhosttyKey::CONTROL_LEFT..=GhosttyKey::CONTROL_RIGHT).contains(&key)
            || (GhosttyKey::META_LEFT..=GhosttyKey::SHIFT_RIGHT).contains(&key)
            || (GhosttyKey::ALT_LEFT..=GhosttyKey::ALT_RIGHT).contains(&key)
            || [
                GhosttyKey::CAPS_LOCK,
                GhosttyKey::NUM_LOCK,
                GhosttyKey::SCROLL_LOCK,
            ]
            .contains(&key);
        if sent && !modifier && input.action != KeyAction::Release {
            self.scroll_to_bottom();
        }
        sent
    }

    /// True if keys go out as Win32 records, unless the program asked for Kitty's.
    fn sync_key_encoder(&mut self) -> bool {
        check(unsafe { ghostty_key_encoder_set_from_terminal(self.key_encoder, self.raw) });
        // ConPTY turns mode 9001 on for itself. A program that asked for xterm's extended keys
        // reads those instead.
        let extended_keys: bool = self
            .get(GhosttyTerminalData::MODIFY_OTHER_KEYS_STATE_2)
            .unwrap_or_default();
        let win32 = self.mode(mode::WIN32_INPUT) && !extended_keys;
        check(unsafe {
            ghostty_key_encoder_set(
                self.key_encoder,
                GhosttyKeyEncoderOption::WIN32_INPUT,
                address(&win32),
            )
        });
        win32
    }

    /// Sends text from an input method.
    pub fn commit_text(&mut self, text: &str) {
        if !text.is_empty() {
            self.send(text.as_bytes().to_vec());
            self.scroll_to_bottom();
        }
    }

    pub fn paste(&mut self, text: &str, allow_unsafe: bool) -> Paste {
        const MIME: &str = "text/plain";

        extern "C" fn read(text: *mut c_void, _: GhosttyString, writer: GhosttyWriter) -> bool {
            let text = unsafe { *text.cast::<&str>() };
            (writer.write)(writer.userdata, text.as_ptr(), text.len())
        }

        let mime = GhosttyString::from(MIME);
        // Text from Windows ends lines with two characters, and a program takes each for an Enter.
        let text = text.replace("\r\n", "\n");
        let mut text = text.as_str();
        let request = GhosttyPaste {
            size: size_of::<GhosttyPaste>(),
            location: 0,
            source: GhosttyPasteSource::CLIPBOARD,
            mimes: &mime,
            mimes_len: 1,
            reader: GhosttyMimeReader {
                read,
                userdata: (&raw mut text).cast(),
            },
            allow_unsafe,
        };
        let mut pasted = false;
        let result = unsafe { ghostty_terminal_paste(self.raw, &request, &mut pasted) };
        if result == GhosttyResult::REJECTED {
            return Paste::NeedsConfirmation;
        }
        check(result);
        if !pasted {
            return Paste::Empty;
        }
        self.send_outgoing();
        self.scroll_to_bottom();
        Paste::Sent
    }

    /// True if the program took the event, so it means nothing to the app.
    pub fn mouse(&mut self, input: &MouseInput, any_button_held: bool) -> bool {
        if !self.mouse_captured() {
            return self.alternate_scroll(input);
        }
        // Shift is how people select text in a program that reads the mouse.
        let shift_captured: bool = self
            .get(GhosttyTerminalData::MOUSE_SHIFT_CAPTURE)
            .unwrap_or_default();
        if input.mods.has(Mods::SHIFT) && !shift_captured {
            return false;
        }

        let size = GhosttyMouseEncoderSize {
            size: size_of::<GhosttyMouseEncoderSize>(),
            screen_width: u32::from(self.size.cols) * self.size.cell_width,
            screen_height: u32::from(self.size.rows) * self.size.cell_height,
            cell_width: self.size.cell_width,
            cell_height: self.size.cell_height,
            padding_top: 0,
            padding_bottom: 0,
            padding_right: 0,
            padding_left: 0,
        };
        let (encoder, event) = (self.mouse_encoder, self.mouse_event);
        unsafe {
            check(ghostty_mouse_encoder_set_from_terminal(encoder, self.raw));
            check(ghostty_mouse_encoder_set(
                encoder,
                GhosttyMouseEncoderOption::SIZE,
                address(&size),
            ));
            check(ghostty_mouse_encoder_set(
                encoder,
                GhosttyMouseEncoderOption::ANY_BUTTON_PRESSED,
                address(&any_button_held),
            ));
            check(ghostty_mouse_event_set_action(
                event,
                match input.action {
                    MouseAction::Press => GhosttyMouseAction::PRESS,
                    MouseAction::Release => GhosttyMouseAction::RELEASE,
                    MouseAction::Motion => GhosttyMouseAction::MOTION,
                },
            ));
            check(match input.button {
                Some(button) => ghostty_mouse_event_set_button(event, button_code(button)),
                None => ghostty_mouse_event_clear_button(event),
            });
            check(ghostty_mouse_event_set_mods(event, input.mods.0));
            check(ghostty_mouse_event_set_position(
                event,
                GhosttyMousePosition {
                    x: input.x,
                    y: input.y,
                },
            ));
        }
        let report = encoded(|buf, len, written| unsafe {
            ghostty_mouse_encoder_encode(encoder, event, buf, len, written)
        });
        // The library drops motion inside one cell, but in pixel mode it repeats the same pixel.
        // Programs with a bounded input queue lose real input to a flood of these.
        let repeated = input.action == MouseAction::Motion && report == self.last_mouse_report;
        if !report.is_empty() && !repeated {
            self.last_mouse_report.clone_from(&report);
            self.send(report);
        }
        // Some modes leave out motion or releases. Those still belong to the program.
        true
    }

    pub fn mouse_captured(&self) -> bool {
        self.get(GhosttyTerminalData::MOUSE_TRACKING)
            .unwrap_or_default()
    }

    /// A full-screen program without mouse support has no history to scroll, so the wheel moves
    /// its cursor instead.
    fn alternate_scroll(&mut self, input: &MouseInput) -> bool {
        let (key, virtual_key) = match (input.action, input.button) {
            (MouseAction::Press, Some(MouseButton::WheelUp)) => (GhosttyKey::ARROW_UP, 0x26),
            (MouseAction::Press, Some(MouseButton::WheelDown)) => (GhosttyKey::ARROW_DOWN, 0x28),
            _ => return false,
        };
        let screen: Option<i32> = self.get(GhosttyTerminalData::ACTIVE_SCREEN);
        if screen != Some(GhosttyTerminalScreen::ALTERNATE) || !self.mode(mode::ALTERNATE_SCROLL) {
            return false;
        }
        let event = self.key_event;
        unsafe {
            check(ghostty_key_event_set_action(event, GhosttyKeyAction::PRESS));
            check(ghostty_key_event_set_key(event, key));
            check(ghostty_key_event_set_mods(event, 0));
            check(ghostty_key_event_set_consumed_mods(event, 0));
            check(ghostty_key_event_set_utf8(event, "".into()));
            check(ghostty_key_event_set_unshifted_codepoint(event, 0));
            check(ghostty_key_event_set_win32(
                event,
                GhosttyKeyEventWin32 {
                    virtual_key,
                    scan_code: 0,
                    extended: false,
                    has_unicode_char: false,
                    unicode_char: 0,
                },
            ));
        }
        self.sync_key_encoder();
        let press = encoded(|buf, len, written| unsafe {
            ghostty_key_encoder_encode(self.key_encoder, event, buf, len, written)
        });
        self.send(press.repeat(self.lines_per_notch()));
        true
    }

    /// How far one notch of the wheel scrolls, as set in Windows.
    pub fn lines_per_notch(&self) -> usize {
        let mut lines = 3u32;
        // Keeps the usual value if it fails.
        let _ = unsafe {
            SystemParametersInfoW(
                SPI_GETWHEELSCROLLLINES,
                0,
                Some((&raw mut lines).cast()),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            )
        };
        match lines {
            // Stands for one page.
            u32::MAX => self.size.rows.into(),
            lines => lines as usize,
        }
    }

    pub fn focus(&mut self, focused: bool) {
        if self.mode(mode::FOCUS_EVENT) {
            let event = if focused {
                GhosttyFocusEvent::GAINED
            } else {
                GhosttyFocusEvent::LOST
            };
            self.send_encoded(|buf, len, written| unsafe {
                ghostty_focus_encode(event, buf, len, written)
            });
        }
    }
}

fn button_code(button: MouseButton) -> i32 {
    match button {
        MouseButton::Left => GhosttyMouseButton::LEFT,
        MouseButton::Right => GhosttyMouseButton::RIGHT,
        MouseButton::Middle => GhosttyMouseButton::MIDDLE,
        MouseButton::WheelUp => GhosttyMouseButton::FOUR,
        MouseButton::WheelDown => GhosttyMouseButton::FIVE,
        MouseButton::WheelLeft => GhosttyMouseButton::SIX,
        MouseButton::WheelRight => GhosttyMouseButton::SEVEN,
        MouseButton::Back => GhosttyMouseButton::EIGHT,
        MouseButton::Forward => GhosttyMouseButton::NINE,
    }
}

/// The character on the key without any modifier, or 0.
fn unshifted(virtual_key: u16) -> u32 {
    // The top bit marks a dead key.
    let char = unsafe { MapVirtualKeyW(virtual_key.into(), MAPVK_VK_TO_CHAR) } & 0x7FFF_FFFF;
    char::from_u32(char)
        .filter(|char| !char.is_control())
        .map_or(0, |char| char.to_lowercase().next().unwrap_or(char).into())
}

/// The library names keys by where they sit on the keyboard, which is what the scan code says.
fn key_code(input: &KeyInput) -> i32 {
    use GhosttyKey::*;
    let (mut scan, mut extended) = (input.scan_code & 0xFF, input.extended);
    if scan == 0 {
        // Synthetic key presses often carry no scan code.
        let mapped = unsafe { MapVirtualKeyW(input.virtual_key.into(), MAPVK_VK_TO_VSC_EX) };
        scan = mapped as u16 & 0xFF;
        extended |= mapped & 0xFF00 == 0xE000;
    }

    const TOP: &[u8] = b"QWERTYUIOP";
    const HOME_ROW: &[u8] = b"ASDFGHJKL";
    const BOTTOM: &[u8] = b"ZXCVBNM";
    let letter = |row: &[u8], first: u16| A + i32::from(row[usize::from(scan - first)] - b'A');

    if extended {
        return match scan {
            0x1C => NUMPAD_ENTER,
            0x1D => CONTROL_RIGHT,
            0x35 => NUMPAD_DIVIDE,
            0x37 => PRINT_SCREEN,
            0x38 => ALT_RIGHT,
            0x45 => NUM_LOCK,
            0x46 => PAUSE,
            0x47 => HOME,
            0x48 => ARROW_UP,
            0x49 => PAGE_UP,
            0x4B => ARROW_LEFT,
            0x4D => ARROW_RIGHT,
            0x4F => END,
            0x50 => ARROW_DOWN,
            0x51 => PAGE_DOWN,
            0x52 => INSERT,
            0x53 => DELETE,
            0x5B => META_LEFT,
            0x5C => META_RIGHT,
            0x5D => CONTEXT_MENU,
            // Some keyboards mark the right Shift as extended.
            0x36 => SHIFT_RIGHT,
            _ => UNIDENTIFIED,
        };
    }
    let digits = (VK_NUMPAD0.0..=VK_NUMPAD9.0).contains(&input.virtual_key)
        || input.virtual_key == VK_DECIMAL.0;
    let numpad = |digit, navigation| if digits { digit } else { navigation };
    match scan {
        0x01 => ESCAPE,
        0x02..=0x0A => DIGIT_1 + i32::from(scan - 0x02),
        0x0B => DIGIT_0,
        0x0C => MINUS,
        0x0D => EQUAL,
        0x0E => BACKSPACE,
        0x0F => TAB,
        0x10..=0x19 => letter(TOP, 0x10),
        0x1A => BRACKET_LEFT,
        0x1B => BRACKET_RIGHT,
        0x1C => ENTER,
        0x1D => CONTROL_LEFT,
        0x1E..=0x26 => letter(HOME_ROW, 0x1E),
        0x27 => SEMICOLON,
        0x28 => QUOTE,
        0x29 => BACKQUOTE,
        0x2A => SHIFT_LEFT,
        0x2B => BACKSLASH,
        0x2C..=0x32 => letter(BOTTOM, 0x2C),
        0x33 => COMMA,
        0x34 => PERIOD,
        0x35 => SLASH,
        0x36 => SHIFT_RIGHT,
        0x37 => NUMPAD_MULTIPLY,
        0x38 => ALT_LEFT,
        0x39 => SPACE,
        0x3A => CAPS_LOCK,
        0x3B..=0x44 => F1 + i32::from(scan - 0x3B),
        0x45 => PAUSE,
        0x46 => SCROLL_LOCK,
        0x47 => numpad(NUMPAD_0 + 7, NUMPAD_HOME),
        0x48 => numpad(NUMPAD_0 + 8, NUMPAD_UP),
        0x49 => numpad(NUMPAD_0 + 9, NUMPAD_PAGE_UP),
        0x4A => NUMPAD_SUBTRACT,
        0x4B => numpad(NUMPAD_0 + 4, NUMPAD_LEFT),
        0x4C => numpad(NUMPAD_0 + 5, NUMPAD_BEGIN),
        0x4D => numpad(NUMPAD_0 + 6, NUMPAD_RIGHT),
        0x4E => NUMPAD_ADD,
        0x4F => numpad(NUMPAD_0 + 1, NUMPAD_END),
        0x50 => numpad(NUMPAD_0 + 2, NUMPAD_DOWN),
        0x51 => numpad(NUMPAD_0 + 3, NUMPAD_PAGE_DOWN),
        0x52 => numpad(NUMPAD_0, NUMPAD_INSERT),
        0x53 => numpad(NUMPAD_DECIMAL, NUMPAD_DELETE),
        0x54 => PRINT_SCREEN,
        0x56 => INTL_BACKSLASH,
        0x57 => F11,
        0x58 => F12,
        0x64..=0x6E => F13 + i32::from(scan - 0x64),
        0x70 => KANA_MODE,
        0x73 => INTL_RO,
        0x76 => F24,
        0x79 => CONVERT,
        0x7B => NON_CONVERT,
        0x7D => INTL_YEN,
        _ => UNIDENTIFIED,
    }
}
