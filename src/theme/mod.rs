//! The two built-in themes, and the color math themes and the interface need.

mod parse;
mod store;

pub(crate) use parse::decode;
pub use parse::{ImportError, parse};
pub use store::ThemeStore;
pub(crate) use store::replace_file;

use crate::model::{Rgb, Theme};

pub const DARK: &str = "moa Dark";
pub const LIGHT: &str = "moa Light";

pub fn dark() -> Theme {
    Theme {
        name: DARK.into(),
        palette: [
            0x2d3e58, 0xeb8d8a, 0x7ebc8b, 0xc9a562, 0x7cb0e5, 0xca96cc, 0x6fb9c1, 0xc3c9cb,
            0x6f8496, 0xffaaa7, 0x97d6a4, 0xe3be7b, 0x9ac9fa, 0xe4afe6, 0x88d3db, 0xf4f2ec,
        ]
        .map(Rgb::hex),
        background: Rgb::hex(0x162133),
        foreground: Rgb::hex(0xdeddd7),
        cursor: Rgb::hex(0xa9bccb),
        cursor_text: Rgb::hex(0x162133),
        selection_background: Rgb::hex(0x34496a),
        selection_foreground: Rgb::hex(0xf1efe8),
    }
}

/// The two whites are slate. Programs print text in them, and it would vanish if they were white.
pub fn light() -> Theme {
    Theme {
        name: LIGHT.into(),
        palette: [
            0x22344f, 0x963235, 0x2f673e, 0x72540e, 0x275c8f, 0x754478, 0x10656d, 0x667b8d,
            0x75899a, 0xb63a3f, 0x317a45, 0x8a650d, 0x276fb1, 0x8e5192, 0x097781, 0x7b90a0,
        ]
        .map(Rgb::hex),
        background: Rgb::hex(0xf1f0eb),
        foreground: Rgb::hex(0x2d4464),
        cursor: Rgb::hex(0x2d4464),
        cursor_text: Rgb::hex(0xf1f0eb),
        selection_background: Rgb::hex(0xc5d1dc),
        selection_foreground: Rgb::hex(0x22344f),
    }
}

fn built_in(name: &str) -> Option<Theme> {
    [dark(), light()]
        .into_iter()
        .find(|theme| theme.name.eq_ignore_ascii_case(name))
}

impl Theme {
    pub fn is_dark(&self) -> bool {
        self.background.is_dark()
    }
}

impl Rgb {
    /// `amount` 0 is `self`, 1 is `other`.
    pub fn mix(self, other: Self, amount: f32) -> Self {
        let channel =
            |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * amount).round() as u8;
        Self::new(
            channel(self.r, other.r),
            channel(self.g, other.g),
            channel(self.b, other.b),
        )
    }

    /// Relative luminance, 0 for black and 1 for white.
    pub fn luminance(self) -> f64 {
        let [r, g, b] = [self.r, self.g, self.b].map(|c| to_linear(f64::from(c) / 255.0));
        0.2126 * r + 0.7152 * g + 0.0722 * b
    }

    /// Contrast ratio, 1 to 21.
    pub fn contrast(self, other: Self) -> f64 {
        let (a, b) = (self.luminance(), other.luminance());
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    /// White text is easier to read on it than black text.
    pub fn is_dark(self) -> bool {
        self.contrast(Self::hex(0xffffff)) > self.contrast(Self::hex(0))
    }
}

/// Undoes the sRGB transfer curve, which Display P3 shares.
fn to_linear(value: f64) -> f64 {
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

fn from_linear(value: f64) -> f64 {
    if value <= 0.0031308 {
        value * 12.92
    } else {
        1.055 * value.powf(1.0 / 2.4) - 0.055
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_themes_are_readable() {
        for theme in [dark(), light()] {
            let on_background = |color: Rgb| color.contrast(theme.background);
            assert!(on_background(theme.foreground) >= 7.0, "{}", theme.name);
            assert!(on_background(theme.palette[8]) >= 3.0, "{}", theme.name);
            for index in (1..=6).chain(9..=14) {
                let contrast = on_background(theme.palette[index]);
                assert!(contrast >= 4.5, "{} {index}: {contrast:.2}", theme.name);
            }
            assert!(
                theme
                    .selection_foreground
                    .contrast(theme.selection_background)
                    >= 7.0
            );
            assert!(theme.cursor_text.contrast(theme.cursor) >= 4.5);
        }
        assert!(dark().is_dark());
        assert!(!light().is_dark());
    }

    #[test]
    fn color_math_matches_known_values() {
        let (black, white) = (Rgb::hex(0), Rgb::hex(0xffffff));
        assert!((black.contrast(white) - 21.0).abs() < 1e-9);
        assert!((Rgb::hex(0x777777).contrast(white) - 4.48).abs() < 0.01);
        assert_eq!(black.mix(white, 0.0), black);
        assert_eq!(black.mix(white, 1.0), white);
        assert_eq!(
            Rgb::hex(0x100000).mix(Rgb::hex(0x200000), 0.5),
            Rgb::hex(0x180000)
        );
    }
}
