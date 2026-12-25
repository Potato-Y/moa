//! Reads theme files. The content decides the format, because people save these files from a
//! browser under any extension.

use std::io;

use super::{dark, from_linear, light, to_linear};
use crate::model::{Rgb, Theme};

const MIN_PALETTE_COLORS: usize = 8;

#[derive(Debug)]
pub enum ImportError {
    Read(io::Error),
    Save(io::Error),
    TooLarge,
    NotATheme,
    /// `background` and `foreground` are true when missing. `palette_colors` counts those found.
    Missing {
        background: bool,
        foreground: bool,
        palette_colors: usize,
    },
}

impl ImportError {
    pub fn message(&self, korean: bool) -> String {
        let pick = |ko: &str, en: &str| if korean { ko } else { en }.to_owned();
        match self {
            Self::Read(error) => {
                format!(
                    "{}: {error}",
                    pick("파일을 읽지 못했습니다", "Could not read the file")
                )
            }
            Self::Save(error) => {
                format!(
                    "{}: {error}",
                    pick("테마를 저장하지 못했습니다", "Could not save the theme")
                )
            }
            Self::TooLarge => pick(
                "파일이 1MiB보다 커서 테마로 가져올 수 없습니다.",
                "The file is larger than 1 MiB, so it cannot be a theme.",
            ),
            Self::NotATheme => pick(
                "테마 파일이 아닙니다. iTerm2 또는 Ghostty 형식의 색상 파일을 선택해 주세요.",
                "This is not a theme file. Choose a color file in the iTerm2 or Ghostty format.",
            ),
            Self::Missing {
                background,
                foreground,
                palette_colors,
            } => {
                let mut parts = Vec::new();
                if *background {
                    parts.push(pick("배경색", "background"));
                }
                if *foreground {
                    parts.push(pick("글자색", "foreground"));
                }
                if *palette_colors < MIN_PALETTE_COLORS {
                    parts.push(if korean {
                        format!("팔레트 색 {MIN_PALETTE_COLORS}개 이상(현재 {palette_colors}개)")
                    } else {
                        format!(
                            "at least {MIN_PALETTE_COLORS} palette colors (found {palette_colors})"
                        )
                    });
                }
                format!(
                    "{}: {}",
                    pick(
                        "테마 파일에 필요한 색이 없습니다",
                        "The theme file is missing colors"
                    ),
                    parts.join(", ")
                )
            }
        }
    }
}

pub fn parse(name: &str, bytes: &[u8]) -> Result<Theme, ImportError> {
    let text = decode(bytes);
    let colors = if text.trim_start().starts_with('<') {
        property_list(&text)
    } else {
        ghostty(&text)
    };
    colors.into_theme(name)
}

/// Windows editors and shells also save text as UTF-16.
pub(crate) fn decode(bytes: &[u8]) -> String {
    let utf16 = |unit: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = bytes[2..]
            .as_chunks()
            .0
            .iter()
            .map(|pair| unit(*pair))
            .collect();
        String::from_utf16_lossy(&units)
    };
    match bytes {
        [0xff, 0xfe, ..] => utf16(u16::from_le_bytes),
        [0xfe, 0xff, ..] => utf16(u16::from_be_bytes),
        [0xef, 0xbb, 0xbf, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}

pub(super) fn to_ghostty(theme: &Theme) -> String {
    let hex = |c: Rgb| format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b);
    let mut text = String::new();
    for (index, color) in theme.palette.iter().enumerate() {
        text += &format!("palette = {index}={}\n", hex(*color));
    }
    for (key, color) in [
        ("background", theme.background),
        ("foreground", theme.foreground),
        ("cursor-color", theme.cursor),
        ("cursor-text", theme.cursor_text),
        ("selection-background", theme.selection_background),
        ("selection-foreground", theme.selection_foreground),
    ] {
        text += &format!("{key} = {}\n", hex(color));
    }
    text
}

#[derive(Default)]
struct Colors {
    palette: [Option<Rgb>; 16],
    background: Option<Rgb>,
    foreground: Option<Rgb>,
    cursor: Option<Rgb>,
    cursor_text: Option<Rgb>,
    selection_background: Option<Rgb>,
    selection_foreground: Option<Rgb>,
}

impl Colors {
    fn into_theme(self, name: &str) -> Result<Theme, ImportError> {
        let palette_colors = self.palette.iter().flatten().count();
        let (background, foreground) = match (self.background, self.foreground) {
            (Some(background), Some(foreground)) if palette_colors >= MIN_PALETTE_COLORS => {
                (background, foreground)
            }
            (None, None) if palette_colors == 0 => return Err(ImportError::NotATheme),
            (background, foreground) => {
                return Err(ImportError::Missing {
                    background: background.is_none(),
                    foreground: foreground.is_none(),
                    palette_colors,
                });
            }
        };
        let more_readable_on = |color: Rgb| {
            if foreground.contrast(color) >= background.contrast(color) {
                foreground
            } else {
                background
            }
        };
        let selection_background =
            self.selection_background
                .unwrap_or_else(|| match self.selection_foreground {
                    Some(text) if more_readable_on(text) == foreground => {
                        foreground.mix(background, 0.25)
                    }
                    _ => background.mix(foreground, 0.25),
                });
        let fallback = if background.is_dark() {
            dark()
        } else {
            light()
        }
        .palette;
        let cursor = self.cursor.unwrap_or(foreground);
        Ok(Theme {
            name: name.into(),
            palette: std::array::from_fn(|i| self.palette[i].unwrap_or(fallback[i])),
            background,
            foreground,
            cursor,
            cursor_text: self.cursor_text.unwrap_or(background),
            selection_background,
            selection_foreground: self
                .selection_foreground
                .unwrap_or_else(|| more_readable_on(selection_background)),
        })
    }
}

fn ghostty(text: &str) -> Colors {
    let mut colors = Colors::default();
    for (key, value) in text.lines().filter_map(|line| line.split_once('=')) {
        let value = value.trim().trim_matches('"');
        let slot = match key.trim() {
            "palette" => {
                if let Some((index, color)) = value.split_once('=')
                    && let Ok(index) = index.trim().parse::<usize>()
                    && let Some(slot) = colors.palette.get_mut(index)
                {
                    *slot = hex(color.trim());
                }
                continue;
            }
            "background" => &mut colors.background,
            "foreground" => &mut colors.foreground,
            "cursor-color" => &mut colors.cursor,
            "cursor-text" => &mut colors.cursor_text,
            "selection-background" => &mut colors.selection_background,
            "selection-foreground" => &mut colors.selection_foreground,
            _ => continue,
        };
        *slot = hex(value);
    }
    colors
}

fn hex(value: &str) -> Option<Rgb> {
    let digits = value.strip_prefix('#').unwrap_or(value);
    let valid = digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_hexdigit());
    valid.then(|| u32::from_str_radix(digits, 16).ok().map(Rgb::hex))?
}

/// Reads only what an iTerm2 color file holds: one dictionary of color dictionaries.
fn property_list(text: &str) -> Colors {
    let mut colors = Colors::default();
    let mut depth = 0usize;
    let mut key = "";
    let mut color_name = "";
    let mut color = PlistColor::default();
    let mut rest = text;
    while let Some((_, tail)) = rest.split_once('<') {
        if let Some(comment) = tail.strip_prefix("!--") {
            rest = comment.split_once("-->").map_or("", |(_, tail)| tail);
            continue;
        }
        let Some((tag, tail)) = tail.split_once('>') else {
            break;
        };
        rest = tail;
        let content = || tail.split('<').next().unwrap_or_default().trim();
        match (tag.split_whitespace().next().unwrap_or_default(), depth) {
            ("dict", _) => {
                depth += 1;
                if depth == 2 {
                    color_name = key;
                    color = PlistColor::default();
                }
            }
            ("/dict", _) => {
                if depth == 2
                    && let Some(slot) = colors.slot(color_name)
                {
                    *slot = color.to_rgb();
                }
                depth = depth.saturating_sub(1);
            }
            ("key", 1 | 2) => key = content(),
            ("real" | "integer", 2) => {
                let value = content().parse().ok().filter(|v: &f64| v.is_finite());
                match key {
                    "Red Component" => color.red = value,
                    "Green Component" => color.green = value,
                    "Blue Component" => color.blue = value,
                    _ => {}
                }
            }
            ("string", 2) if key == "Color Space" => color.p3 = content() == "P3",
            _ => {}
        }
    }
    colors
}

impl Colors {
    fn slot(&mut self, plist_name: &str) -> Option<&mut Option<Rgb>> {
        Some(match plist_name {
            "Background Color" => &mut self.background,
            "Foreground Color" => &mut self.foreground,
            "Cursor Color" => &mut self.cursor,
            "Cursor Text Color" => &mut self.cursor_text,
            "Selection Color" => &mut self.selection_background,
            "Selected Text Color" => &mut self.selection_foreground,
            _ => {
                let index = plist_name.strip_prefix("Ansi ")?.strip_suffix(" Color")?;
                self.palette.get_mut(index.parse::<usize>().ok()?)?
            }
        })
    }
}

#[derive(Default)]
struct PlistColor {
    red: Option<f64>,
    green: Option<f64>,
    blue: Option<f64>,
    p3: bool,
}

impl PlistColor {
    fn to_rgb(&self) -> Option<Rgb> {
        let mut channels = [self.red?, self.green?, self.blue?].map(|c| c.clamp(0.0, 1.0));
        if self.p3 {
            let [r, g, b] = channels.map(to_linear);
            channels = [
                1.2249401 * r - 0.2249401 * g,
                -0.0420570 * r + 1.0420570 * g,
                -0.0196376 * r - 0.0786360 * g + 1.0982736 * b,
            ]
            .map(|c| from_linear(c).clamp(0.0, 1.0));
        }
        let [r, g, b] = channels.map(|c| (c * 255.0).round() as u8);
        Some(Rgb::new(r, g, b))
    }
}
