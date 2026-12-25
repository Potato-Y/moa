//! Key bindings. Everything about an action, apart from what it does, is in the `actions!` table.

use std::fmt;

use windows::Win32::UI::Input::KeyboardAndMouse::*;

use crate::model::Mods;

const SHIFT: u16 = Mods::SHIFT;
const CTRL: u16 = Mods::CTRL;
const CTRL_SHIFT: u16 = CTRL | SHIFT;

pub struct ActionInfo {
    pub action: Action,
    /// The settings file has `key.<name>`.
    pub name: &'static str,
    pub korean: &'static str,
    pub english: &'static str,
    pub default: Chord,
}

macro_rules! actions {
    ($($action:ident $name:literal $korean:literal $english:literal $mods:expr, $key:expr;)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Action {
            $($action),*
        }

        /// In the order of the enum, so `action as usize` is the index.
        pub const ACTIONS: &[ActionInfo] = &[$(ActionInfo {
            action: Action::$action,
            name: $name,
            korean: $korean,
            english: $english,
            default: Chord { mods: $mods, virtual_key: $key.0 },
        }),*];
    };
}

actions! {
    NewTab "new_tab" "새 탭" "New tab" CTRL_SHIFT, VK_T;
    NewWindow "new_window" "새 창" "New window" CTRL_SHIFT, VK_N;
    CloseTab "close_tab" "탭 닫기" "Close tab" CTRL_SHIFT, VK_W;
    NextTab "next_tab" "다음 탭" "Next tab" CTRL, VK_TAB;
    PreviousTab "previous_tab" "이전 탭" "Previous tab" CTRL_SHIFT, VK_TAB;
    Copy "copy" "복사" "Copy" CTRL_SHIFT, VK_C;
    Paste "paste" "붙여넣기" "Paste" CTRL_SHIFT, VK_V;
    CopyOrInterrupt "copy_or_interrupt" "선택했으면 복사, 아니면 중단" "Copy the selection, or interrupt" CTRL, VK_C;
    PasteText "paste_text" "클립보드에 글자가 있으면 붙여넣기" "Paste if the clipboard has text" CTRL, VK_V;
    SelectAll "select_all" "모두 선택" "Select all" CTRL_SHIFT, VK_A;
    FontLarger "font_larger" "글자 크게" "Larger text" CTRL, VK_OEM_PLUS;
    FontSmaller "font_smaller" "글자 작게" "Smaller text" CTRL, VK_OEM_MINUS;
    FontReset "font_reset" "글자 크기 되돌리기" "Reset text size" CTRL, VK_0;
    Settings "settings" "설정" "Settings" CTRL, VK_OEM_COMMA;
    SwitchFocus "switch_focus" "설정과 터미널 전환" "Switch between settings and terminal" 0, VK_F6;
    FullScreen "full_screen" "전체 화면" "Full screen" 0, VK_F11;
    ScrollPageUp "scroll_page_up" "한 화면 위로" "Scroll up one page" SHIFT, VK_PRIOR;
    ScrollPageDown "scroll_page_down" "한 화면 아래로" "Scroll down one page" SHIFT, VK_NEXT;
    ScrollTop "scroll_top" "맨 위로" "Scroll to the top" CTRL_SHIFT, VK_HOME;
    ScrollBottom "scroll_bottom" "맨 아래로" "Scroll to the bottom" CTRL_SHIFT, VK_END;
}

impl Action {
    pub fn info(self) -> &'static ActionInfo {
        &ACTIONS[self as usize]
    }
}

const MODIFIERS: [(&str, u16); 4] = [
    ("ctrl", Mods::CTRL),
    ("alt", Mods::ALT),
    ("shift", Mods::SHIFT),
    ("win", Mods::SUPER),
];

/// Letters, digits, and F keys are not listed because their codes follow from their names.
const KEYS: [(&str, VIRTUAL_KEY); 41] = [
    ("comma", VK_OEM_COMMA),
    (".", VK_OEM_PERIOD),
    ("=", VK_OEM_PLUS),
    ("-", VK_OEM_MINUS),
    (";", VK_OEM_1),
    ("/", VK_OEM_2),
    ("`", VK_OEM_3),
    ("[", VK_OEM_4),
    ("\\", VK_OEM_5),
    ("]", VK_OEM_6),
    ("'", VK_OEM_7),
    ("space", VK_SPACE),
    ("tab", VK_TAB),
    ("enter", VK_RETURN),
    ("escape", VK_ESCAPE),
    ("backspace", VK_BACK),
    ("insert", VK_INSERT),
    ("delete", VK_DELETE),
    ("home", VK_HOME),
    ("end", VK_END),
    ("pageup", VK_PRIOR),
    ("pagedown", VK_NEXT),
    ("left", VK_LEFT),
    ("up", VK_UP),
    ("right", VK_RIGHT),
    ("down", VK_DOWN),
    ("numpad0", VK_NUMPAD0),
    ("numpad1", VK_NUMPAD1),
    ("numpad2", VK_NUMPAD2),
    ("numpad3", VK_NUMPAD3),
    ("numpad4", VK_NUMPAD4),
    ("numpad5", VK_NUMPAD5),
    ("numpad6", VK_NUMPAD6),
    ("numpad7", VK_NUMPAD7),
    ("numpad8", VK_NUMPAD8),
    ("numpad9", VK_NUMPAD9),
    ("numpad_add", VK_ADD),
    ("numpad_subtract", VK_SUBTRACT),
    ("numpad_multiply", VK_MULTIPLY),
    ("numpad_divide", VK_DIVIDE),
    ("numpad_decimal", VK_DECIMAL),
];

/// A key with its modifiers. It never holds a key that people type text with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chord {
    mods: u16,
    virtual_key: u16,
}

impl Chord {
    /// `None` when the chord would take plain typing away, or when moa has no name for the key.
    pub fn new(mods: Mods, virtual_key: u16) -> Option<Self> {
        let mods = held(mods);
        let allowed = match mods {
            0 => is_function_key(virtual_key),
            SHIFT => !types_text(virtual_key),
            _ => true,
        };
        (allowed && key_name(virtual_key).is_some()).then_some(Self { mods, virtual_key })
    }

    /// Reads `ctrl+shift+t`.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.to_ascii_lowercase();
        let mut parts = text.split('+').map(str::trim);
        let virtual_key = key_code(parts.next_back()?)?;
        let mut mods = 0;
        for part in parts {
            mods |= MODIFIERS.iter().find(|(name, _)| *name == part)?.1;
        }
        Self::new(Mods(mods), virtual_key)
    }
}

impl fmt::Display for Chord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (name, bit) in MODIFIERS {
            if self.mods & bit != 0 {
                write!(f, "{name}+")?;
            }
        }
        f.write_str(&key_name(self.virtual_key).unwrap_or_default())
    }
}

/// Drops the lock keys and which side a modifier is on.
fn held(mods: Mods) -> u16 {
    mods.0 & (Mods::SHIFT | Mods::CTRL | Mods::ALT | Mods::SUPER)
}

fn is_function_key(virtual_key: u16) -> bool {
    (VK_F1.0..=VK_F24.0).contains(&virtual_key)
}

fn types_text(virtual_key: u16) -> bool {
    virtual_key == VK_SPACE.0
        || (VK_0.0..=VK_Z.0).contains(&virtual_key)
        || (VK_NUMPAD0.0..=VK_DIVIDE.0).contains(&virtual_key)
        || (VK_OEM_1.0..=VK_OEM_7.0).contains(&virtual_key)
}

fn key_name(virtual_key: u16) -> Option<String> {
    if is_function_key(virtual_key) {
        return Some(format!("f{}", virtual_key - VK_F1.0 + 1));
    }
    if let Some((name, _)) = KEYS.iter().find(|(_, key)| key.0 == virtual_key) {
        return Some((*name).into());
    }
    let character = char::from(u8::try_from(virtual_key).ok()?);
    (character.is_ascii_digit() || character.is_ascii_uppercase())
        .then(|| character.to_ascii_lowercase().into())
}

/// `name` is lowercase.
fn key_code(name: &str) -> Option<u16> {
    if let Some((_, key)) = KEYS.iter().find(|(key_name, _)| *key_name == name) {
        return Some(key.0);
    }
    if let [character @ (b'0'..=b'9' | b'a'..=b'z')] = name.as_bytes() {
        return Some(character.to_ascii_uppercase().into());
    }
    let number: u16 = name.strip_prefix('f')?.parse().ok()?;
    (1..=24).contains(&number).then(|| VK_F1.0 + number - 1)
}

/// One chord or none per action. No two actions share a chord.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyBindings([Option<Chord>; ACTIONS.len()]);

impl Default for KeyBindings {
    fn default() -> Self {
        Self(std::array::from_fn(|i| Some(ACTIONS[i].default)))
    }
}

impl KeyBindings {
    pub fn action_for(&self, mods: Mods, virtual_key: u16) -> Option<Action> {
        let pressed = Chord {
            mods: held(mods),
            virtual_key,
        };
        let index = self.0.iter().position(|chord| *chord == Some(pressed))?;
        Some(ACTIONS[index].action)
    }

    pub fn chord(&self, action: Action) -> Option<Chord> {
        self.0[action as usize]
    }

    /// Returns the action that lost the chord.
    pub fn set(&mut self, action: Action, chord: Option<Chord>) -> Option<Action> {
        self.0[action as usize] = None;
        let loser = chord.and_then(|chord| self.action_for(Mods(chord.mods), chord.virtual_key));
        if let Some(loser) = loser {
            self.0[loser as usize] = None;
        }
        self.0[action as usize] = chord;
        loser
    }

    /// Back to the default chord. Returns the action that lost it.
    pub fn reset(&mut self, action: Action) -> Option<Action> {
        self.set(action, Some(action.info().default))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RIGHT_CTRL_CAPS: u16 = Mods::CTRL | Mods::RIGHT_CTRL | Mods::CAPS_LOCK | Mods::NUM_LOCK;

    #[test]
    fn defaults_are_the_documented_ones() {
        let expected = "new_tab ctrl+shift+t, new_window ctrl+shift+n, close_tab ctrl+shift+w, \
            next_tab ctrl+tab, previous_tab ctrl+shift+tab, copy ctrl+shift+c, \
            paste ctrl+shift+v, copy_or_interrupt ctrl+c, paste_text ctrl+v, \
            select_all ctrl+shift+a, font_larger ctrl+=, font_smaller ctrl+-, \
            font_reset ctrl+0, settings ctrl+comma, switch_focus f6, full_screen f11, \
            scroll_page_up shift+pageup, scroll_page_down shift+pagedown, \
            scroll_top ctrl+shift+home, scroll_bottom ctrl+shift+end";
        let actual: Vec<String> = ACTIONS
            .iter()
            .map(|info| format!("{} {}", info.name, info.default))
            .collect();
        assert_eq!(actual.join(", "), expected);

        let keys = KeyBindings::default();
        for info in ACTIONS {
            let Chord { mods, virtual_key } = info.default;
            assert_eq!(Chord::parse(&info.default.to_string()), Some(info.default));
            assert_eq!(keys.action_for(Mods(mods), virtual_key), Some(info.action));
        }
    }

    #[test]
    fn every_named_key_survives_a_round_trip() {
        let mut named = 0;
        for virtual_key in 0..=0x1ff {
            if let Some(chord) = Chord::new(Mods(Mods::CTRL), virtual_key) {
                assert_eq!(Chord::parse(&chord.to_string()), Some(chord));
                named += 1;
            }
        }
        assert_eq!(named, KEYS.len() + 26 + 10 + 24);
    }

    #[test]
    fn typing_cannot_be_bound() {
        for text in [
            "a",
            "shift+a",
            "7",
            "shift+=",
            "space",
            "shift+space",
            "enter",
            "numpad1",
            "pageup",
        ] {
            assert_eq!(Chord::parse(text), None, "{text}");
        }
        for text in ["f5", "shift+f5", "alt+a", "ctrl+space", "shift+insert"] {
            assert_eq!(Chord::parse(text).unwrap().to_string(), text);
        }
    }

    #[test]
    fn parsing_is_lenient_about_order_and_case_only() {
        let chord = Chord::parse("Shift + CTRL+ T").unwrap();
        assert_eq!(chord.to_string(), "ctrl+shift+t");
        for text in [
            "", "+", "ctrl", "ctrl+", "ctrl++", "hyper+t", "ctrl+f25", "ctrl+f0", "ctrl+한",
        ] {
            assert_eq!(Chord::parse(text), None, "{text}");
        }
    }

    #[test]
    fn lock_keys_and_sides_do_not_matter() {
        let keys = KeyBindings::default();
        let action = keys.action_for(Mods(RIGHT_CTRL_CAPS), VK_C.0);
        assert_eq!(action, Some(Action::CopyOrInterrupt));
        assert_eq!(keys.action_for(Mods(Mods::CTRL | Mods::ALT), VK_C.0), None);
        assert_eq!(keys.action_for(Mods(0), VK_C.0), None);
    }

    #[test]
    fn a_chord_moves_to_the_action_that_takes_it() {
        let mut keys = KeyBindings::default();
        let chord = Chord::parse("ctrl+shift+t");
        assert_eq!(keys.set(Action::Settings, chord), Some(Action::NewTab));
        assert_eq!(keys.chord(Action::NewTab), None);
        assert_eq!(
            keys.action_for(Mods(CTRL_SHIFT), VK_T.0),
            Some(Action::Settings)
        );
        assert_eq!(keys.action_for(Mods(CTRL), VK_OEM_COMMA.0), None);
        assert_eq!(keys.set(Action::Settings, chord), None);
        assert_eq!(keys.reset(Action::NewTab), Some(Action::Settings));
        assert_eq!(keys.reset(Action::Settings), None);
        assert_eq!(keys, KeyBindings::default());
        assert_eq!(keys.set(Action::Paste, None), None);
        assert_eq!(keys.action_for(Mods(CTRL_SHIFT), VK_V.0), None);
    }
}
