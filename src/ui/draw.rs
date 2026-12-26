//! Text, shapes, and icons.

use super::{Id, RectF, SizeF, colors::Colors, motion::Motion};
use crate::model::Rgb;
use std::cell::OnceCell;
use std::ops::Range;
use windows::Foundation::Numerics::{Matrix3x2, Vector2};
use windows::Win32::Graphics::{
    Direct2D::{
        Common::{D2D_RECT_F, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_OPEN},
        D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_CAP_STYLE_ROUND, D2D1_DRAW_TEXT_OPTIONS_CLIP,
        D2D1_ELLIPSE, D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC, D2D1_LINE_JOIN_ROUND,
        D2D1_ROUNDED_RECT, D2D1_STROKE_STYLE_PROPERTIES, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
        ID2D1DeviceContext, ID2D1Factory, ID2D1SolidColorBrush, ID2D1StrokeStyle,
    },
    DirectWrite::*,
    Imaging::{
        CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICBitmapSource,
        IWICImagingFactory, WICConvertBitmapSource,
    },
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, HICON, IMAGE_ICON, LR_DEFAULTCOLOR, LoadImageW,
};
use windows::core::{HSTRING, PCWSTR, Result, w};

/// The newer face is drawn for small sizes, but Windows 10 does not have it.
const FAMILIES: [&str; 2] = ["Segoe UI Variable Text", "Segoe UI"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Type {
    Body,
    Strong,
    Small,
    SmallStrong,
    Title,
    Large,
}

impl Type {
    const ALL: [Self; 6] = [
        Self::Body,
        Self::Strong,
        Self::Small,
        Self::SmallStrong,
        Self::Title,
        Self::Large,
    ];

    const fn size(self) -> f32 {
        match self {
            Self::Body | Self::Strong => 13.0,
            Self::Small | Self::SmallStrong => 12.0,
            Self::Title => 15.0,
            Self::Large => 22.0,
        }
    }

    pub const fn line(self) -> f32 {
        match self {
            Self::Body | Self::Strong => 18.0,
            Self::Small | Self::SmallStrong => 16.0,
            Self::Title => 20.0,
            Self::Large => 28.0,
        }
    }

    const fn weight(self) -> DWRITE_FONT_WEIGHT {
        match self {
            Self::Body | Self::Small => DWRITE_FONT_WEIGHT_NORMAL,
            _ => DWRITE_FONT_WEIGHT_SEMI_BOLD,
        }
    }
}

pub struct Text {
    factory: IDWriteFactory,
    /// By `Type as usize`, each with its ellipsis.
    formats: [(IDWriteTextFormat, IDWriteInlineObject); 6],
}

impl Text {
    pub fn new() -> Result<Self> {
        let factory: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
        let family = FAMILIES
            .into_iter()
            .find(|name| has_family(&factory, name).unwrap_or(false))
            .unwrap_or(FAMILIES[1]);
        let family = HSTRING::from(family);
        let formats = Type::ALL.map(|ty| -> Result<_> {
            unsafe {
                let format = factory.CreateTextFormat(
                    &family,
                    None,
                    ty.weight(),
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    ty.size(),
                    // Also makes shared ideographs look Korean.
                    w!("ko-kr"),
                )?;
                // Puts both capital letters and Hangul near the middle of the line.
                let baseline = ty.line() / 2.0 + 0.375 * ty.size();
                format.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, ty.line(), baseline)?;
                let ellipsis = factory.CreateEllipsisTrimmingSign(&format)?;
                Ok((format, ellipsis))
            }
        });
        let [a, b, c, d, e, f] = formats;
        Ok(Self {
            factory,
            formats: [a?, b?, c?, d?, e?, f?],
        })
    }

    /// One line that ends in an ellipsis when it does not fit.
    pub fn line(&self, text: &str, ty: Type, width: f32) -> Result<IDWriteTextLayout> {
        let (_, ellipsis) = &self.formats[ty as usize];
        let layout = self.wrapped(text, ty, width)?;
        let trimming = DWRITE_TRIMMING {
            granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
            ..Default::default()
        };
        unsafe {
            layout.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            layout.SetTrimming(&trimming, ellipsis)?;
        }
        Ok(layout)
    }

    pub fn wrapped(&self, text: &str, ty: Type, width: f32) -> Result<IDWriteTextLayout> {
        let utf16 = units(text);
        let (format, _) = &self.formats[ty as usize];
        unsafe {
            self.factory
                .CreateTextLayout(&utf16, format, width.max(0.0), f32::MAX)
        }
    }

    /// How wide the text is on one line, rounded up.
    pub fn width(&self, text: &str, ty: Type) -> f32 {
        self.wrapped(text, ty, f32::MAX)
            .map_or(0.0, |layout| extent(&layout).width)
    }

    /// How tall the text is when it wraps at `width`.
    pub fn height(&self, text: &str, ty: Type, width: f32) -> f32 {
        self.wrapped(text, ty, width)
            .map_or(0.0, |layout| extent(&layout).height)
    }

    /// Where part of a wrapped text is, for a text at the top left.
    pub fn find(&self, text: &str, ty: Type, width: f32, part: Range<usize>) -> RectF {
        let range = utf16_range(text, part);
        let mut found = [DWRITE_HIT_TEST_METRICS::default(); 4];
        let mut count = 0;
        let result = self.wrapped(text, ty, width).and_then(|layout| unsafe {
            layout.HitTestTextRange(
                range.startPosition,
                range.length,
                0.0,
                0.0,
                Some(&mut found),
                &mut count,
            )
        });
        if result.is_err() {
            return RectF::default();
        }
        let DWRITE_HIT_TEST_METRICS {
            left,
            top,
            width,
            height,
            ..
        } = found[0];
        RectF::new(left, top, width, height)
    }
}

fn has_family(factory: &IDWriteFactory, name: &str) -> Result<bool> {
    let mut fonts = None;
    let (mut index, mut exists) = (0, false.into());
    unsafe {
        factory.GetSystemFontCollection(&mut fonts, false)?;
        if let Some(fonts) = fonts {
            fonts.FindFamilyName(&HSTRING::from(name), &mut index, &mut exists)?;
        }
    }
    Ok(exists.as_bool())
}

/// Text for DirectWrite, which breaks a line inside Korean words unless something holds them
/// together.
fn units(text: &str) -> Vec<u16> {
    const JOINER: char = '\u{2060}';
    let hangul = |c: char| ('가'..='힣').contains(&c);
    let mut units = Vec::with_capacity(text.len());
    let mut before = ' ';
    for c in text.chars() {
        for c in (hangul(before) && hangul(c))
            .then_some(JOINER)
            .into_iter()
            .chain([c])
        {
            units.extend_from_slice(c.encode_utf16(&mut [0; 2]));
        }
        before = c;
    }
    units
}

fn utf16_range(text: &str, part: Range<usize>) -> DWRITE_TEXT_RANGE {
    DWRITE_TEXT_RANGE {
        startPosition: units(&text[..part.start]).len() as u32,
        length: units(&text[part]).len() as u32,
    }
}

fn extent(layout: &IDWriteTextLayout) -> SizeF {
    let mut metrics = DWRITE_TEXT_METRICS::default();
    let _ = unsafe { layout.GetMetrics(&mut metrics) };
    SizeF {
        width: metrics.widthIncludingTrailingWhitespace.ceil(),
        height: metrics.height,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Plus,
    Minus,
    Close,
    More,
    Check,
    Back,
    Forward,
    Leave,
    Reset,
    Alert,
}

impl Icon {
    /// Strokes around the origin. A stroke of one point is a dot.
    fn strokes(self) -> Vec<Vec<(f32, f32)>> {
        match self {
            Self::Plus => vec![vec![(-5.0, 0.0), (5.0, 0.0)], vec![(0.0, -5.0), (0.0, 5.0)]],
            Self::Minus => vec![vec![(-4.5, 0.0), (4.5, 0.0)]],
            Self::Close => vec![
                vec![(-4.0, -4.0), (4.0, 4.0)],
                vec![(4.0, -4.0), (-4.0, 4.0)],
            ],
            Self::More => vec![vec![(-5.0, 0.0)], vec![(0.0, 0.0)], vec![(5.0, 0.0)]],
            Self::Check => vec![vec![(-5.0, 0.5), (-1.5, 4.0), (5.0, -3.5)]],
            Self::Back => vec![vec![(2.0, -4.5), (-2.5, 0.0), (2.0, 4.5)]],
            Self::Forward => vec![vec![(-1.5, -4.0), (2.5, 0.0), (-1.5, 4.0)]],
            Self::Leave => vec![
                vec![(-4.0, 3.25), (2.5, -3.25)],
                vec![(-2.5, -3.25), (2.5, -3.25), (2.5, 1.75)],
            ],
            // Three quarters of a circle that ends in an arrow at the top left.
            Self::Reset => {
                let arc = (0..=24).map(|step| {
                    let angle = (-140.0 + 11.5 * step as f32).to_radians();
                    (5.0 * angle.cos(), 5.0 * angle.sin() + 0.5)
                });
                vec![
                    arc.collect(),
                    vec![(-4.4, -6.0), (-4.2, -2.6), (-0.8, -2.8)],
                ]
            }
            Self::Alert => vec![vec![(0.0, -5.0), (0.0, 1.0)], vec![(0.0, 4.75)]],
        }
    }
}

/// The icon of moa in its largest size, or `None` in a program without it. Loaded when it is first
/// drawn.
pub type AppIcon = OnceCell<Option<IWICBitmapSource>>;

fn load_app_icon() -> Result<IWICBitmapSource> {
    const LARGEST: i32 = 256;
    unsafe {
        let program = GetModuleHandleW(None)?.into();
        #[expect(
            clippy::manual_dangling_ptr,
            reason = "a resource number, not a pointer"
        )]
        let name = PCWSTR(1 as *const u16);
        let icon = LoadImageW(
            Some(program),
            name,
            IMAGE_ICON,
            LARGEST,
            LARGEST,
            LR_DEFAULTCOLOR,
        )?;
        let icon = HICON(icon.0);
        let bitmap = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
            .and_then(|factory: IWICImagingFactory| factory.CreateBitmapFromHICON(icon));
        let _ = DestroyIcon(icon);
        WICConvertBitmapSource(&GUID_WICPixelFormat32bppPBGRA, &bitmap?)
    }
}

/// Draws one frame of the interface.
pub struct Canvas<'a> {
    dc: &'a ID2D1DeviceContext,
    brush: ID2D1SolidColorBrush,
    factory: ID2D1Factory,
    round: ID2D1StrokeStyle,
    /// Physical pixels per unit.
    scale: f32,
    alpha: f32,
    pub text: &'a Text,
    app_icon: &'a AppIcon,
    pub motion: &'a mut Motion,
    pub colors: Colors,
    /// What the pointer is on, and which part of it.
    pub hover: Option<(Id, u8)>,
}

impl<'a> Canvas<'a> {
    pub fn new(
        dc: &'a ID2D1DeviceContext,
        text: &'a Text,
        app_icon: &'a AppIcon,
        motion: &'a mut Motion,
        colors: Colors,
        hover: Option<(Id, u8)>,
    ) -> Result<Self> {
        unsafe {
            let (mut dpi, mut same) = (96.0, 96.0);
            dc.GetDpi(&mut dpi, &mut same);
            // Color fringes need an opaque background, and the window is not opaque everywhere.
            dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let factory = dc.GetFactory()?;
            let round = D2D1_STROKE_STYLE_PROPERTIES {
                startCap: D2D1_CAP_STYLE_ROUND,
                endCap: D2D1_CAP_STYLE_ROUND,
                lineJoin: D2D1_LINE_JOIN_ROUND,
                ..Default::default()
            };
            Ok(Self {
                dc,
                brush: dc.CreateSolidColorBrush(&color(Rgb::default(), 1.0), None)?,
                round: factory.CreateStrokeStyle(&round, None)?,
                factory,
                scale: dpi / 96.0,
                alpha: 1.0,
                text,
                app_icon,
                motion,
                colors,
                hover,
            })
        }
    }

    /// Everything drawn inside is this much weaker.
    pub fn faded(&mut self, alpha: f32, draw: impl FnOnce(&mut Self) -> Result<()>) -> Result<()> {
        let before = self.alpha;
        self.alpha *= alpha;
        let result = draw(self);
        self.alpha = before;
        result
    }

    pub fn clipped(
        &mut self,
        rect: RectF,
        draw: impl FnOnce(&mut Self) -> Result<()>,
    ) -> Result<()> {
        let rect = self.snapped(rect);
        unsafe {
            self.dc
                .PushAxisAlignedClip(&rect, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE)
        };
        let result = draw(self);
        unsafe { self.dc.PopAxisAlignedClip() };
        result
    }

    /// Everything drawn inside is moved by this much, in whole pixels.
    pub fn shifted(
        &mut self,
        x: f32,
        y: f32,
        draw: impl FnOnce(&mut Self) -> Result<()>,
    ) -> Result<()> {
        let snap = |value: f32| (value * self.scale).round() / self.scale;
        let mut before = Matrix3x2::default();
        unsafe {
            self.dc.GetTransform(&mut before);
            let moved = Matrix3x2::translation(snap(x), snap(y)) * before;
            self.dc.SetTransform(&moved);
        }
        let result = draw(self);
        unsafe { self.dc.SetTransform(&before) };
        result
    }

    /// From 0 to 1 while the pointer is on this part.
    pub fn hovered(&mut self, id: Id, part: u8) -> f32 {
        let target = f32::from(self.hover == Some((id, part)));
        self.motion.value((id, part), target, 0.0, 100)
    }

    /// Edges on whole pixels, so they stay crisp at every scale.
    fn snapped(&self, rect: RectF) -> D2D_RECT_F {
        let snap = |value: f32| (value * self.scale).round() / self.scale;
        D2D_RECT_F {
            left: snap(rect.x),
            top: snap(rect.y),
            right: snap(rect.right()),
            bottom: snap(rect.bottom()),
        }
    }

    fn ink(&self, rgb: Rgb) -> &ID2D1SolidColorBrush {
        unsafe { self.brush.SetColor(&color(rgb, self.alpha)) };
        &self.brush
    }

    pub fn fill(&self, rect: RectF, radius: f32, color: Rgb) {
        let rect = rounded(self.snapped(rect), radius);
        unsafe { self.dc.FillRoundedRectangle(&rect, self.ink(color)) };
    }

    /// Drawn inside the edge.
    pub fn outline(&self, rect: RectF, radius: f32, color: Rgb, width: f32) {
        let width = (width * self.scale).floor().max(1.0) / self.scale;
        let edge = self.snapped(rect);
        let inner = D2D_RECT_F {
            left: edge.left + width / 2.0,
            top: edge.top + width / 2.0,
            right: edge.right - width / 2.0,
            bottom: edge.bottom - width / 2.0,
        };
        let rect = rounded(inner, radius - width / 2.0);
        unsafe {
            self.dc
                .DrawRoundedRectangle(&rect, self.ink(color), width, None)
        };
    }

    /// A line one pixel tall.
    pub fn hairline(&self, x: f32, y: f32, width: f32) {
        let mut rect = self.snapped(RectF::new(x, y, width, 0.0));
        rect.bottom = rect.top + 1.0 / self.scale;
        unsafe { self.dc.FillRectangle(&rect, self.ink(self.colors.hairline)) };
    }

    pub fn disc(&self, (x, y): (f32, f32), radius: f32, color: Rgb) {
        let disc = D2D1_ELLIPSE {
            point: Vector2 { x, y },
            radiusX: radius,
            radiusY: radius,
        };
        unsafe { self.dc.FillEllipse(&disc, self.ink(color)) };
    }

    pub fn icon(&self, icon: Icon, (x, y): (f32, f32), color: Rgb) -> Result<()> {
        for stroke in icon.strokes() {
            if let [(dx, dy)] = stroke[..] {
                self.disc((x + dx, y + dy), 1.25, color);
                continue;
            }
            let points: Vec<_> = stroke
                .iter()
                .map(|(dx, dy)| Vector2 {
                    x: x + dx,
                    y: y + dy,
                })
                .collect();
            unsafe {
                let path = self.factory.CreatePathGeometry()?;
                let sink = path.Open()?;
                sink.BeginFigure(points[0], D2D1_FIGURE_BEGIN_HOLLOW);
                sink.AddLines(&points[1..]);
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
                sink.Close()?;
                self.dc
                    .DrawGeometry(&path, self.ink(color), 1.5, &self.round);
            }
        }
        Ok(())
    }

    pub fn app_icon(&self, rect: RectF) -> Result<()> {
        if let Some(icon) = self.app_icon.get_or_init(|| load_app_icon().ok()) {
            let rect = self.snapped(rect);
            let smooth = D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC;
            unsafe {
                let bitmap = self.dc.CreateBitmapFromWicBitmap(icon, None)?;
                self.dc
                    .DrawBitmap(&bitmap, Some(&rect), self.alpha, smooth, None, None);
            }
        }
        Ok(())
    }

    /// One line in the vertical middle of `rect`.
    pub fn write(&self, text: &str, ty: Type, rect: RectF, align: Align, color: Rgb) -> Result<()> {
        self.write_line(
            self.text.line(text, ty, rect.width)?,
            ty,
            rect,
            align,
            color,
        )
    }

    /// Like `write`, in a font of the user's.
    pub fn write_in(&self, family: &str, text: &str, rect: RectF, color: Rgb) -> Result<()> {
        let layout = self.text.line(text, Type::Body, rect.width)?;
        let all = DWRITE_TEXT_RANGE {
            startPosition: 0,
            length: u32::MAX,
        };
        unsafe { layout.SetFontFamilyName(&HSTRING::from(family), all)? };
        self.write_line(layout, Type::Body, rect, Align::Left, color)
    }

    fn write_line(
        &self,
        layout: IDWriteTextLayout,
        ty: Type,
        rect: RectF,
        align: Align,
        color: Rgb,
    ) -> Result<()> {
        unsafe {
            layout.SetTextAlignment(match align {
                Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                Align::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
            })?
        };
        self.place(&layout, rect.x, rect.center().1 - ty.line() / 2.0, color);
        Ok(())
    }

    /// Several lines from the top left of `rect`.
    pub fn write_wrapped(&self, text: &str, ty: Type, rect: RectF, color: Rgb) -> Result<()> {
        let layout = self.text.wrapped(text, ty, rect.width)?;
        unsafe { layout.SetMaxHeight(rect.height)? };
        self.place(&layout, rect.x, rect.y, color);
        Ok(())
    }

    /// Like `write_wrapped`, with one part shown as a link.
    pub fn write_linked(
        &self,
        text: &str,
        link: Range<usize>,
        ty: Type,
        rect: RectF,
        color: Rgb,
    ) -> Result<()> {
        let layout = self.text.wrapped(text, ty, rect.width)?;
        let range = utf16_range(text, link);
        unsafe {
            let brush = self
                .dc
                .CreateSolidColorBrush(&self::color(self.colors.link, self.alpha), None)?;
            layout.SetDrawingEffect(&brush, range)?;
            layout.SetUnderline(true, range)?;
        }
        self.place(&layout, rect.x, rect.y, color);
        Ok(())
    }

    fn place(&self, layout: &IDWriteTextLayout, x: f32, y: f32, color: Rgb) {
        unsafe {
            self.dc.DrawTextLayout(
                Vector2 { x, y },
                layout,
                self.ink(color),
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
            )
        };
    }

    /// One ring per pixel, each fainter than the one inside it. Every pixel is blended once, because
    /// stacked faint layers round to whole color steps and turn the shadow purple.
    pub fn shadow(&mut self, rect: RectF, radius: f32, spread: f32, strength: f32) {
        let strength = strength * self.colors.shadow * self.alpha;
        let pixel = 1.0 / self.scale;
        let count = (spread * self.scale) as i32;
        let before = self.alpha;
        let rect = rect.shift(0.0, spread / 6.0);
        self.alpha = strength;
        self.fill(rect, radius, Rgb::default());
        for ring in 1..=count {
            let left = 1.0 - ring as f32 / (count + 1) as f32;
            let out = ring as f32 * pixel;
            self.alpha = strength * left * left;
            self.outline(rect.inset(-out, -out), radius + out, Rgb::default(), pixel);
        }
        self.alpha = before;
    }

    /// The faint edge of a chosen part. In dark themes its lighter fill is enough.
    pub fn lift(&mut self, rect: RectF, radius: f32) {
        if !self.colors.surface.is_dark() {
            self.shadow(rect, radius, 3.0, 0.7);
        }
    }

    /// A surface that floats over the terminal.
    pub fn raise(&mut self, rect: RectF, radius: f32, spread: f32) {
        self.shadow(rect, radius, spread, 1.0);
        self.fill(rect, radius, self.colors.surface);
        self.outline(rect, radius, self.colors.hairline, 1.0);
    }

    /// A button that is only its icon.
    pub fn icon_button(
        &mut self,
        id: Id,
        icon: Icon,
        rect: RectF,
        hover: Rgb,
        ink: Rgb,
    ) -> Result<()> {
        let amount = self.hovered(id, 0);
        self.faded(amount, |canvas| {
            canvas.fill(rect, 8.0, hover);
            Ok(())
        })?;
        self.icon(icon, rect.center(), ink)
    }
}

fn rounded(rect: D2D_RECT_F, radius: f32) -> D2D1_ROUNDED_RECT {
    // A radius beyond half the side would turn the ends into points.
    let limit = (rect.right - rect.left).min(rect.bottom - rect.top) / 2.0;
    let radius = radius.min(limit).max(0.0);
    D2D1_ROUNDED_RECT {
        rect,
        radiusX: radius,
        radiusY: radius,
    }
}

fn color(rgb: Rgb, alpha: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: f32::from(rgb.r) / 255.0,
        g: f32::from(rgb.g) / 255.0,
        b: f32::from(rgb.b) / 255.0,
        a: alpha,
    }
}
