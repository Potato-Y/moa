use crate::model::Cell;
use std::collections::HashMap;
use windows::Win32::Globalization::{GetUserDefaultLocaleName, NormalizationC, NormalizeString};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_CLUSTER_METRICS, DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_METRICS,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_ITALIC, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_LINE_SPACING_METHOD_UNIFORM,
    DWRITE_TEXT_METRICS, DWRITE_TEXT_RANGE, DWRITE_UNICODE_RANGE, DWRITE_WORD_WRAPPING_NO_WRAP,
    DWriteCreateFactory, IDWriteFactory2, IDWriteFont, IDWriteFontCollection, IDWriteFontFace1,
    IDWriteFontFallback, IDWriteFontFamily, IDWriteTextFormat, IDWriteTextFormat1,
    IDWriteTextLayout, IDWriteTextLayout1,
};
use windows::core::{Error, HSTRING, Interface, PCWSTR, Result, w};

/// Windows ships Consolas everywhere, but Cascadia Mono only in newer versions.
const DEFAULT_FAMILIES: [&str; 2] = ["Cascadia Mono", "Consolas"];

/// Asked before the system's own fallback, which picks a different font for some of them.
const HANGUL: [DWRITE_UNICODE_RANGE; 5] = [
    range(0x1100, 0x11FF),
    range(0x3130, 0x318F),
    range(0xA960, 0xA97F),
    range(0xAC00, 0xD7A3),
    range(0xD7B0, 0xD7FF),
];

/// Shaped text beyond this many units is dropped. A full screen needs a few thousand.
const CACHE_LIMIT: usize = 8192;

const ALL: DWRITE_TEXT_RANGE = DWRITE_TEXT_RANGE {
    startPosition: 0,
    length: u32::MAX,
};

#[derive(Clone, Debug, PartialEq)]
pub struct FontSettings {
    /// Empty, or a font that is not installed: the default font.
    pub family: String,
    pub size_pt: f32,
    /// 1.0 is the font's own line height.
    pub line_height: f32,
}

/// In pixels, from the top left of a cell.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CellMetrics {
    pub width: u32,
    pub height: u32,
    pub baseline: f32,
    /// Thickness of underlines and of light box lines.
    pub line: u32,
    pub underline: u32,
    pub strikethrough: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Style {
    pub bold: bool,
    pub italic: bool,
}

impl Style {
    pub const ALL: [Self; 4] = [
        Self::new(false, false),
        Self::new(true, false),
        Self::new(false, true),
        Self::new(true, true),
    ];

    const fn new(bold: bool, italic: bool) -> Self {
        Self { bold, italic }
    }

    pub fn of(cell: &Cell) -> Self {
        Self::new(cell.bold, cell.italic)
    }

    fn index(self) -> usize {
        usize::from(self.bold) + 2 * usize::from(self.italic)
    }
}

/// Text placed on the grid. Draw it at the left edge of its first cell plus `shift`.
#[derive(Clone)]
pub(super) struct Shaped {
    pub layout: IDWriteTextLayout,
    pub shift: f32,
}

/// How a piece of text is fitted to the grid.
#[derive(Clone, Copy)]
pub(super) enum Fit {
    /// Each character of the main font gets a cell of its own.
    Run,
    /// One cluster centered in this many cells.
    Cluster { cells: usize },
}

pub(super) struct Shaper {
    factory: IDWriteFactory2,
    font: IDWriteFont,
    /// By `Style::index`.
    formats: [IDWriteTextFormat; 4],
    metrics: CellMetrics,
    /// By `Style::index`, then runs, narrow clusters, and wide clusters.
    cache: [[HashMap<Box<str>, Shaped>; 3]; 4],
    cached: usize,
}

impl Shaper {
    pub fn new(factory: &IDWriteFactory2, settings: &FontSettings, dpi: f32) -> Result<Self> {
        let em = settings.size_pt * dpi / 72.0;
        let family = find_family(&system_fonts(factory)?, &settings.family)?;
        let font = regular_font(&family)?;
        let metrics = measure(&font, em, settings.line_height)?;
        let name = HSTRING::from(family_name(&family, w!("en-us"))?);
        let locale = HSTRING::from(user_locale());
        let fallback = font_fallback(factory)?;
        let format = |style: Style| -> Result<IDWriteTextFormat> {
            unsafe {
                let format: IDWriteTextFormat1 = factory
                    .CreateTextFormat(
                        &name,
                        None,
                        if style.bold {
                            DWRITE_FONT_WEIGHT_BOLD
                        } else {
                            DWRITE_FONT_WEIGHT_NORMAL
                        },
                        if style.italic {
                            DWRITE_FONT_STYLE_ITALIC
                        } else {
                            DWRITE_FONT_STYLE_NORMAL
                        },
                        DWRITE_FONT_STRETCH_NORMAL,
                        em,
                        &locale,
                    )?
                    .cast()?;
                format.SetFontFallback(&fallback)?;
                format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                // Fixes the baseline, whichever fallback font a glyph comes from.
                format.SetLineSpacing(
                    DWRITE_LINE_SPACING_METHOD_UNIFORM,
                    metrics.height as f32,
                    metrics.baseline,
                )?;
                format.cast()
            }
        };
        let [regular, bold, italic, bold_italic] = Style::ALL.map(format);
        Ok(Self {
            factory: factory.clone(),
            font,
            formats: [regular?, bold?, italic?, bold_italic?],
            metrics,
            cache: Default::default(),
            cached: 0,
        })
    }

    pub fn metrics(&self) -> CellMetrics {
        self.metrics
    }

    /// Whether the main font draws `c` in one cell, so neighbors can be shaped together.
    pub fn joins_run(&self, c: char) -> bool {
        match c {
            '!'..='~' => true,
            // The layout engine reorders right-to-left scripts, but a terminal's cells are already
            // in visual order.
            '\u{590}'..='\u{8FF}' | '\u{FB1D}'..='\u{FDFF}' | '\u{FE70}'..='\u{FEFF}' => false,
            // Runs count one UTF-16 unit per cell.
            '\u{A1}'..='\u{FFFF}' => {
                unsafe { self.font.HasCharacter(c.into()) }.is_ok_and(|found| found.as_bool())
            }
            _ => false,
        }
    }

    pub fn shape(&mut self, text: &str, style: Style, fit: Fit) -> Result<Shaped> {
        let slot = match fit {
            Fit::Run => 0,
            Fit::Cluster { cells } => cells,
        };
        if let Some(shaped) = self.cache[style.index()][slot].get(text) {
            return Ok(shaped.clone());
        }
        if self.cached >= CACHE_LIMIT {
            self.cache = Default::default();
            self.cached = 0;
        }
        let mut utf16: Vec<u16> = text.encode_utf16().collect();
        if matches!(fit, Fit::Cluster { .. }) {
            utf16 = composed(utf16);
        }
        let layout = unsafe {
            self.factory.CreateTextLayout(
                &utf16,
                &self.formats[style.index()],
                f32::MAX,
                self.metrics.height as f32,
            )?
        };
        if text.contains('\u{FE0F}') {
            // Asks for a color emoji, even if the main font has a plain glyph for it.
            unsafe { layout.SetFontFamilyName(w!("Segoe UI Emoji"), ALL)? };
        }
        let shift = match fit {
            Fit::Run => {
                self.spread(&layout, utf16.len())?;
                0.0
            }
            Fit::Cluster { cells } => self.center(&layout, cells)?,
        };
        let shaped = Shaped { layout, shift };
        self.cache[style.index()][slot].insert(text.into(), shaped.clone());
        self.cached += 1;
        Ok(shaped)
    }

    /// Gives every character the width of a cell, with the glyph in the middle.
    fn spread(&self, layout: &IDWriteTextLayout, length: usize) -> Result<()> {
        let layout: IDWriteTextLayout1 = layout.cast()?;
        let mut clusters = vec![DWRITE_CLUSTER_METRICS::default(); length];
        let mut count = 0;
        unsafe { layout.GetClusterMetrics(Some(&mut clusters), &mut count)? };
        let mut start = 0;
        for same in
            clusters[..count as usize].chunk_by(|a, b| (a.width, a.length) == (b.width, b.length))
        {
            let length = u32::from(same[0].length);
            let spare = (length * self.metrics.width) as f32 - same[0].width;
            let range = DWRITE_TEXT_RANGE {
                startPosition: start,
                length: length * same.len() as u32,
            };
            unsafe { layout.SetCharacterSpacing(spare / 2.0, spare / 2.0, 0.0, range)? };
            start += range.length;
        }
        Ok(())
    }

    fn center(&self, layout: &IDWriteTextLayout, cells: usize) -> Result<f32> {
        let room = (cells as u32 * self.metrics.width) as f32;
        let mut width = layout_width(layout)?;
        if width > room {
            unsafe { layout.SetFontSize(self.formats[0].GetFontSize() * room / width, ALL)? };
            width = layout_width(layout)?;
        }
        Ok(((room - width) / 2.0).round())
    }
}

/// DirectWrite does not join Hangul that arrives as separate consonants and vowels, the way file
/// names from macOS do.
fn composed(text: Vec<u16>) -> Vec<u16> {
    let mut buffer = vec![0; text.len() * 3];
    let length = unsafe { NormalizeString(NormalizationC, &text, Some(&mut buffer)) };
    match usize::try_from(length) {
        Ok(length) if length > 0 => {
            buffer.truncate(length);
            buffer
        }
        _ => text,
    }
}

fn layout_width(layout: &IDWriteTextLayout) -> Result<f32> {
    let mut metrics = DWRITE_TEXT_METRICS::default();
    unsafe { layout.GetMetrics(&mut metrics)? };
    Ok(metrics.widthIncludingTrailingWhitespace)
}

fn measure(font: &IDWriteFont, em: f32, line_height: f32) -> Result<CellMetrics> {
    let mut font_metrics = DWRITE_FONT_METRICS::default();
    unsafe { font.GetMetrics(&mut font_metrics) };
    let scale = em / f32::from(font_metrics.designUnitsPerEm);
    let [advance] = advances(font, ['0'])?;
    let width = (advance as f32 * scale).round().max(1.0);
    let ascent = f32::from(font_metrics.ascent) * scale;
    let descent = f32::from(font_metrics.descent) * scale;
    let gap = f32::from(font_metrics.lineGap) * scale;
    let height = ((ascent + descent + gap) * line_height).round().max(1.0);
    let baseline = ((height - ascent - descent) / 2.0 + ascent).round();
    let line = (width / 8.0).round().max(1.0);
    let clamped = |y: f32| y.round().clamp(0.0, (height - line).max(0.0)) as u32;
    Ok(CellMetrics {
        width: width as u32,
        height: height as u32,
        baseline,
        line: line as u32,
        underline: clamped(baseline - f32::from(font_metrics.underlinePosition) * scale),
        strikethrough: clamped(baseline - f32::from(font_metrics.strikethroughPosition) * scale),
    })
}

/// In design units. A character the font does not have counts as zero.
fn advances<const N: usize>(font: &IDWriteFont, characters: [char; N]) -> Result<[i32; N]> {
    let characters = characters.map(u32::from);
    let mut glyphs = [0; N];
    let mut advances = [0; N];
    unsafe {
        let face = font.CreateFontFace()?.cast::<IDWriteFontFace1>()?;
        face.GetGlyphIndices(characters.as_ptr(), N as u32, glyphs.as_mut_ptr())?;
        face.GetDesignGlyphAdvances(N as u32, glyphs.as_ptr(), advances.as_mut_ptr(), false)?;
    }
    for (advance, glyph) in advances.iter_mut().zip(glyphs) {
        if glyph == 0 {
            *advance = 0;
        }
    }
    Ok(advances)
}

/// Families whose Latin letters all share one width, by the name the user knows them by. Opens
/// every installed font, so call it once and keep the result.
pub fn monospace_families() -> Vec<String> {
    let list = || -> Result<Vec<String>> {
        let factory: IDWriteFactory2 = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
        let fonts = system_fonts(&factory)?;
        let locale = HSTRING::from(user_locale());
        let monospace = |index| -> Result<Option<String>> {
            let family = unsafe { fonts.GetFontFamily(index)? };
            let [zero, others @ ..] = advances(&regular_font(&family)?, ['0', 'i', 'W', '.'])?;
            if zero == 0 || others.iter().any(|&other| other != zero) {
                return Ok(None);
            }
            family_name(&family, PCWSTR(locale.as_ptr())).map(Some)
        };
        let count = unsafe { fonts.GetFontFamilyCount() };
        // One damaged font must not hide the others.
        Ok((0..count)
            .filter_map(|index| monospace(index).ok().flatten())
            .collect())
    };
    let mut names = list().unwrap_or_default();
    names.sort_unstable();
    names
}

fn system_fonts(factory: &IDWriteFactory2) -> Result<IDWriteFontCollection> {
    let mut fonts = None;
    unsafe { factory.GetSystemFontCollection(&mut fonts, false)? };
    fonts.ok_or_else(Error::empty)
}

fn find_family(fonts: &IDWriteFontCollection, wanted: &str) -> Result<IDWriteFontFamily> {
    for name in [wanted].into_iter().chain(DEFAULT_FAMILIES) {
        let (mut index, mut exists) = (0, false.into());
        unsafe { fonts.FindFamilyName(&HSTRING::from(name), &mut index, &mut exists)? };
        if exists.as_bool() {
            return unsafe { fonts.GetFontFamily(index) };
        }
    }
    unsafe { fonts.GetFontFamily(0) }
}

fn regular_font(family: &IDWriteFontFamily) -> Result<IDWriteFont> {
    unsafe {
        family.GetFirstMatchingFont(
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            DWRITE_FONT_STYLE_NORMAL,
        )
    }
}

fn family_name(family: &IDWriteFontFamily, locale: PCWSTR) -> Result<String> {
    unsafe {
        let names = family.GetFamilyNames()?;
        let (mut index, mut exists) = (0, false.into());
        for locale in [locale, w!("en-us")] {
            names.FindLocaleName(locale, &mut index, &mut exists)?;
            if exists.as_bool() {
                break;
            }
            index = 0;
        }
        let mut name = vec![0; names.GetStringLength(index)? as usize + 1];
        names.GetString(index, &mut name)?;
        name.pop();
        Ok(String::from_utf16_lossy(&name))
    }
}

fn user_locale() -> String {
    let mut buffer = [0; 85];
    let length = unsafe { GetUserDefaultLocaleName(&mut buffer) };
    String::from_utf16_lossy(&buffer[..(length as usize).saturating_sub(1)])
}

fn font_fallback(factory: &IDWriteFactory2) -> Result<IDWriteFontFallback> {
    unsafe {
        let builder = factory.CreateFontFallbackBuilder()?;
        let malgun = [w!("Malgun Gothic").as_ptr()];
        builder.AddMapping(&HANGUL, &malgun, None, None, None, 1.0)?;
        builder.AddMappings(&factory.GetSystemFontFallback()?)?;
        builder.CreateFontFallback()
    }
}

const fn range(first: u32, last: u32) -> DWRITE_UNICODE_RANGE {
    DWRITE_UNICODE_RANGE { first, last }
}
