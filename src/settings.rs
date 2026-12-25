//! What people can change, kept as `key = value` lines in the `config` file.

use std::{
    fs, io,
    ops::RangeInclusive,
    path::{Path, PathBuf},
};

use crate::{
    keys::{ACTIONS, Chord, KeyBindings},
    model::CursorShape,
    theme,
};

pub const FONT_SIZE: RangeInclusive<f32> = 6.0..=72.0;
pub const LINE_HEIGHT: RangeInclusive<f32> = 0.8..=2.0;
pub const PADDING: RangeInclusive<u32> = 0..=64;
pub const OPACITY: RangeInclusive<f32> = 0.3..=1.0;
pub const SCROLLBACK_LINES: RangeInclusive<u32> = 0..=1_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bell {
    Off,
    Visual,
    Sound,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RightClick {
    Menu,
    Paste,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowPlacement {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub maximized: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub theme: String,
    /// Empty lets the renderer pick.
    pub font_family: String,
    pub font_size: f32,
    pub line_height: f32,
    pub padding: u32,
    pub opacity: f32,
    pub cursor: CursorShape,
    pub cursor_blink: bool,

    /// `None` lets the engine pick.
    pub shell: Option<String>,
    /// `None` is the user's home folder.
    pub start_dir: Option<PathBuf>,
    pub scrollback_lines: u32,
    pub bell: Bell,

    pub copy_on_select: bool,
    pub right_click: RightClick,
    pub confirm_multiline_paste: bool,

    pub restore_window: bool,
    /// Only matters while a program is running.
    pub confirm_close: bool,
    pub check_updates: bool,
    pub window: Option<WindowPlacement>,
    pub keys: KeyBindings,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: theme::DARK.into(),
            font_family: String::new(),
            font_size: 12.0,
            line_height: 1.0,
            padding: 10,
            opacity: 1.0,
            cursor: CursorShape::Block,
            cursor_blink: true,
            shell: None,
            start_dir: None,
            scrollback_lines: 10_000,
            bell: Bell::Visual,
            copy_on_select: false,
            right_click: RightClick::Menu,
            confirm_multiline_paste: true,
            restore_window: true,
            confirm_close: true,
            check_updates: true,
            window: None,
            keys: KeyBindings::default(),
        }
    }
}

const CURSORS: [(&str, CursorShape); 4] = [
    ("block", CursorShape::Block),
    ("hollow", CursorShape::HollowBlock),
    ("bar", CursorShape::Bar),
    ("underline", CursorShape::Underline),
];
const BELLS: [(&str, Bell); 3] = [
    ("off", Bell::Off),
    ("visual", Bell::Visual),
    ("sound", Bell::Sound),
];
const RIGHT_CLICKS: [(&str, RightClick); 2] =
    [("menu", RightClick::Menu), ("paste", RightClick::Paste)];

impl Settings {
    /// `dir` is `%APPDATA%\moa`. A value that is missing or makes no sense keeps its default.
    pub fn load(dir: &Path) -> Self {
        let text = theme::decode(&fs::read(dir.join("config")).unwrap_or_default());
        let mut settings = Self::default();
        for (key, value) in text.lines().filter_map(|line| line.split_once('=')) {
            settings.read(key.trim(), value.trim());
        }
        settings
    }

    /// Keeps comments and lines it does not know.
    pub fn save(&self, dir: &Path) -> io::Result<()> {
        let path = dir.join("config");
        let old = match fs::read(&path) {
            Ok(bytes) => theme::decode(&bytes),
            Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
            Err(error) => return Err(error),
        };
        let mut entries = self.entries();
        let mut lines = Vec::new();
        for line in old.lines() {
            let key = line.split_once('=').map(|(key, _)| key.trim());
            match entries
                .iter_mut()
                .find(|entry| Some(entry.key.as_str()) == key)
            {
                Some(entry) => lines.extend(entry.take_line()),
                None => lines.push(line.into()),
            }
        }
        lines.extend(entries.iter_mut().filter_map(Entry::take_line));
        let newline = if old.contains("\r\n") { "\r\n" } else { "\n" };
        theme::replace_file(dir, &path, &(lines.join(newline) + newline))
    }

    fn read(&mut self, key: &str, value: &str) {
        match key {
            "theme" if !value.is_empty() => self.theme = value.into(),
            "font_family" => self.font_family = value.into(),
            "font_size" => read_f32(&mut self.font_size, value, FONT_SIZE),
            "line_height" => read_f32(&mut self.line_height, value, LINE_HEIGHT),
            "padding" => read_u32(&mut self.padding, value, PADDING),
            "opacity" => read_f32(&mut self.opacity, value, OPACITY),
            "cursor" => read_name(&mut self.cursor, value, &CURSORS),
            "cursor_blink" => read_bool(&mut self.cursor_blink, value),
            "shell" => self.shell = (!value.is_empty()).then(|| value.into()),
            "start_dir" => self.start_dir = (!value.is_empty()).then(|| value.into()),
            "scrollback_lines" => read_u32(&mut self.scrollback_lines, value, SCROLLBACK_LINES),
            "bell" => read_name(&mut self.bell, value, &BELLS),
            "copy_on_select" => read_bool(&mut self.copy_on_select, value),
            "right_click" => read_name(&mut self.right_click, value, &RIGHT_CLICKS),
            "confirm_multiline_paste" => read_bool(&mut self.confirm_multiline_paste, value),
            "restore_window" => read_bool(&mut self.restore_window, value),
            "confirm_close" => read_bool(&mut self.confirm_close, value),
            "check_updates" => read_bool(&mut self.check_updates, value),
            "window" => self.window = parse_window(value),
            _ => {
                let name = key.strip_prefix("key.");
                if let Some(info) = ACTIONS.iter().find(|info| Some(info.name) == name) {
                    let chord = Chord::parse(value);
                    if chord.is_some() || value == "none" {
                        self.keys.set(info.action, chord);
                    }
                }
            }
        }
    }

    fn entries(&self) -> Vec<Entry> {
        let start_dir = self.start_dir.as_deref().unwrap_or(Path::new(""));
        let mut entries: Vec<Entry> = [
            ("theme", self.theme.clone()),
            ("font_family", self.font_family.clone()),
            ("font_size", self.font_size.to_string()),
            ("line_height", self.line_height.to_string()),
            ("padding", self.padding.to_string()),
            ("opacity", self.opacity.to_string()),
            ("cursor", name_of(self.cursor, &CURSORS)),
            ("cursor_blink", self.cursor_blink.to_string()),
            ("shell", self.shell.clone().unwrap_or_default()),
            ("start_dir", start_dir.to_string_lossy().into()),
            ("scrollback_lines", self.scrollback_lines.to_string()),
            ("bell", name_of(self.bell, &BELLS)),
            ("copy_on_select", self.copy_on_select.to_string()),
            ("right_click", name_of(self.right_click, &RIGHT_CLICKS)),
            (
                "confirm_multiline_paste",
                self.confirm_multiline_paste.to_string(),
            ),
            ("restore_window", self.restore_window.to_string()),
            ("confirm_close", self.confirm_close.to_string()),
            ("check_updates", self.check_updates.to_string()),
            ("window", self.window.map(print_window).unwrap_or_default()),
        ]
        .map(|(key, value)| Entry {
            key: key.into(),
            value: Some(value),
        })
        .into();
        entries.extend(ACTIONS.iter().map(|info| {
            let chord = self.keys.chord(info.action);
            let changed = chord != Some(info.default);
            Entry {
                key: format!("key.{}", info.name),
                value: changed.then(|| chord.map_or("none".into(), |chord| chord.to_string())),
            }
        }));
        entries
    }
}

struct Entry {
    key: String,
    /// `None` leaves the key out of the file.
    value: Option<String>,
}

impl Entry {
    /// The line, once.
    fn take_line(&mut self) -> Option<String> {
        // A pasted line break would turn the rest of the value into another setting.
        let value = self.value.take()?.replace(char::is_control, " ");
        Some(format!("{} = {}", self.key, value.trim()).trim_end().into())
    }
}

fn read_f32(slot: &mut f32, value: &str, range: RangeInclusive<f32>) {
    if let Ok(number) = value.parse::<f32>()
        && !number.is_nan()
    {
        *slot = number.clamp(*range.start(), *range.end());
    }
}

fn read_u32(slot: &mut u32, value: &str, range: RangeInclusive<u32>) {
    if let Ok(number) = value.parse::<i64>() {
        *slot = number.clamp((*range.start()).into(), (*range.end()).into()) as u32;
    }
}

fn read_bool(slot: &mut bool, value: &str) {
    if let Ok(value) = value.parse() {
        *slot = value;
    }
}

fn read_name<T: Copy>(slot: &mut T, value: &str, names: &[(&str, T)]) {
    if let Some((_, value)) = names.iter().find(|(name, _)| *name == value) {
        *slot = *value;
    }
}

fn name_of<T: Copy + PartialEq>(value: T, names: &[(&str, T)]) -> String {
    let name = names.iter().find(|(_, named)| *named == value);
    name.map_or_else(String::new, |(name, _)| (*name).into())
}

/// Reads `x y width height`, with `maximized` after it for a maximized window.
fn parse_window(value: &str) -> Option<WindowPlacement> {
    let (numbers, maximized) = match value.strip_suffix("maximized") {
        Some(numbers) => (numbers, true),
        None => (value, false),
    };
    let numbers: Result<Vec<i32>, _> = numbers.split_whitespace().map(str::parse).collect();
    match numbers.ok()?[..] {
        [x, y, width, height] if width > 0 && height > 0 => Some(WindowPlacement {
            x,
            y,
            width,
            height,
            maximized,
        }),
        _ => None,
    }
}

fn print_window(window: WindowPlacement) -> String {
    let suffix = if window.maximized { " maximized" } else { "" };
    format!(
        "{} {} {} {}{suffix}",
        window.x, window.y, window.width, window.height
    )
}
