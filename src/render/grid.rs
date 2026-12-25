use super::boxdraw::{self, Area, CellArt, Pen};
use super::gfx::{create_target, upload};
use super::text::{CellMetrics, Fit, FontSettings, Shaper, Style};
use super::{Gfx, color, rect};
use crate::model::{
    Cell, CellText, CellWidth, CursorShape, Frame, ImageKey, ImageLayer, ImagePixels, Line,
    PixelRect, Placement, Preedit, Rgb, Theme, Underline,
};
use std::collections::HashMap;
use std::ops::RangeInclusive;
use windows::Foundation::Numerics::{Matrix3x2, Vector2};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_ALIASED, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
    D2D1_DEVICE_CONTEXT_OPTIONS_NONE, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
    D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC, D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
    D2D1_PRIMITIVE_BLEND_COPY, D2D1_PRIMITIVE_BLEND_SOURCE_OVER, D2D1_TEXT_ANTIALIAS_MODE,
    D2D1_TEXT_ANTIALIAS_MODE_ALIASED, D2D1_TEXT_ANTIALIAS_MODE_CLEARTYPE,
    D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE, ID2D1Bitmap1, ID2D1DeviceContext, ID2D1DrawingStateBlock,
    ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::DirectWrite::IDWriteTextLayout;
use windows::Win32::UI::WindowsAndMessaging::{
    FE_FONTSMOOTHINGCLEARTYPE, SPI_GETFONTSMOOTHING, SPI_GETFONTSMOOTHINGTYPE,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
};
use windows::core::{BOOL, Result};

pub struct PaintOptions<'a> {
    pub theme: &'a Theme,
    /// Without focus the cursor is a hollow block.
    pub focused: bool,
    /// False during the dark half of a blink.
    pub cursor_on: bool,
    pub cursor_shape_override: Option<CursorShape>,
    pub preedit: Option<&'a Preedit>,
    /// Applies to the frame background only. Colors set by a program stay opaque.
    pub background_opacity: f32,
}

/// Draws frames for one font at one size. Make a new one when either changes.
pub struct GridPainter {
    /// Its own context, so redrawing rows never disturbs the caller's drawing.
    dc: ID2D1DeviceContext,
    saved_state: ID2D1DrawingStateBlock,
    ink: Ink,
    drawn: Option<Drawn>,
    /// `None` for images the device cannot hold.
    images: HashMap<ImageKey, Option<ID2D1Bitmap1>>,
    smoothing: D2D1_TEXT_ANTIALIAS_MODE,
}

/// The rows as last drawn, without anything that lies above the text.
struct Drawn {
    rows: ID2D1Bitmap1,
    basis: Basis,
}

/// Everything outside the rows themselves that their pixels depend on.
#[derive(PartialEq)]
struct Basis {
    size: (u16, u16),
    background: Rgb,
    opacity: f32,
    selection: (Rgb, Rgb),
    images: Vec<Placement>,
}

impl GridPainter {
    pub fn new(gfx: &Gfx, font: &FontSettings, dpi: f32) -> Result<Self> {
        let text = Shaper::new(&gfx.dwrite, font, dpi)?;
        unsafe {
            let dc = gfx
                .device
                .CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            dc.SetDpi(96.0, 96.0);
            Ok(Self {
                saved_state: dc.GetFactory()?.CreateDrawingStateBlock(None, None)?,
                ink: Ink {
                    art: CellArt::new(&dc, text.metrics())?,
                    brush: dc.CreateSolidColorBrush(&color(Rgb::default(), 1.0), None)?,
                    text,
                    run: String::new(),
                },
                dc,
                drawn: None,
                images: HashMap::new(),
                smoothing: system_smoothing(),
            })
        }
    }

    pub fn metrics(&self) -> CellMetrics {
        self.ink.text.metrics()
    }

    /// Redraws every row next time. Needed after a skipped frame, and after the system's font
    /// smoothing setting changed.
    pub fn invalidate(&mut self) {
        self.drawn = None;
        self.smoothing = system_smoothing();
    }

    /// Replaces the pixels of the grid, whose top left is at `origin`. Call it between
    /// [`Gfx::begin`] and [`Gfx::present`].
    ///
    /// Rows that are not marked dirty keep what was drawn before, so every frame with dirty rows
    /// has to be painted once.
    pub fn paint(
        &mut self,
        dc: &ID2D1DeviceContext,
        origin: (f32, f32),
        frame: &Frame,
        options: &PaintOptions,
        images: &mut dyn FnMut(ImageKey) -> Option<ImagePixels>,
    ) -> Result<()> {
        self.load_images(&frame.images, images);
        self.draw_rows(frame, options)?;
        unsafe {
            dc.SaveDrawingState(&self.saved_state);
            dc.SetTransform(&Matrix3x2::translation(origin.0.round(), origin.1.round()));
            let result = self.compose(dc, frame, options);
            dc.RestoreDrawingState(&self.saved_state);
            result
        }
    }

    /// Where the composition is drawn, in pixels from the top left of the grid. `None` while the
    /// cursor is scrolled out of view.
    pub fn preedit_rect(&self, frame: &Frame, preedit: &Preedit) -> Option<PixelRect> {
        let CellMetrics { width, height, .. } = self.metrics();
        let composition = Composition::new(frame, preedit)?;
        let start = composition.col.max(0) as u32;
        let end = (composition.col + composition.cells.len() as i32).min(frame.cols.into()) as u32;
        Some(PixelRect {
            x: start * width,
            y: u32::from(frame.cursor.row) * height,
            width: end.saturating_sub(start) * width,
            height,
        })
    }

    fn load_images(
        &mut self,
        placements: &[Placement],
        source: &mut dyn FnMut(ImageKey) -> Option<ImagePixels>,
    ) {
        self.images
            .retain(|key, _| placements.iter().any(|placement| placement.image == *key));
        for key in placements.iter().map(|placement| placement.image) {
            if !self.images.contains_key(&key)
                && let Some(pixels) = source(key)
            {
                let complete = pixels.rgba.len() as u64
                    == u64::from(pixels.width) * u64::from(pixels.height) * 4;
                let bitmap = complete.then(|| upload(&self.dc, &pixels).ok()).flatten();
                self.images.insert(key, bitmap);
            }
        }
    }

    fn draw_rows(&mut self, frame: &Frame, options: &PaintOptions) -> Result<()> {
        let basis = Basis {
            size: (frame.cols, frame.rows),
            background: frame.background,
            opacity: options.background_opacity,
            selection: (
                options.theme.selection_background,
                options.theme.selection_foreground,
            ),
            images: frame
                .images
                .iter()
                .filter(|placement| placement.layer != ImageLayer::AboveText)
                .filter(|placement| self.images.contains_key(&placement.image))
                .copied()
                .collect(),
        };
        let kept = self.drawn.take();
        let size = kept.as_ref().map(|drawn| drawn.basis.size);
        let same = kept.as_ref().is_some_and(|drawn| drawn.basis == basis);
        if same && !frame.lines.iter().any(|line| line.dirty) {
            self.drawn = kept;
            return Ok(());
        }
        let rows = match kept {
            Some(drawn) if size == Some(basis.size) => drawn.rows,
            _ => {
                let CellMetrics { width, height, .. } = self.metrics();
                let (cols, rows) = (u32::from(frame.cols), u32::from(frame.rows));
                create_target(&self.dc, cols * width, rows * height)?
            }
        };
        // An image can cover any row, and its layers interleave with those of the text.
        let all = !same || !basis.images.is_empty();
        let result = unsafe {
            self.dc.SetTarget(&rows);
            self.dc.BeginDraw();
            let mode = self.text_mode(options);
            self.dc.SetTextAntialiasMode(mode);
            let drawing = self.draw_layers(frame, options.theme, options.background_opacity, all);
            let ending = self.dc.EndDraw(None, None);
            self.dc.SetTarget(None);
            drawing.and(ending)
        };
        if result.is_ok() {
            self.drawn = Some(Drawn { rows, basis });
        }
        result
    }

    fn draw_layers(&mut self, frame: &Frame, theme: &Theme, opacity: f32, all: bool) -> Result<()> {
        let CellMetrics { width, height, .. } = self.metrics();
        let (width, height) = (width as f32, height as f32);
        let grid_width = f32::from(frame.cols) * width;
        let lines = || {
            (0..frame.rows)
                .zip(&frame.lines)
                .filter(|(_, line)| all || line.dirty)
                .map(|(row, line)| (f32::from(row) * height, line))
        };
        unsafe {
            self.dc.SetPrimitiveBlend(D2D1_PRIMITIVE_BLEND_COPY);
            self.ink.brush.SetColor(&color(frame.background, opacity));
            for (y, _) in lines() {
                self.dc
                    .FillRectangle(&rect(0.0, y, grid_width, height), &self.ink.brush);
            }
            self.dc.SetPrimitiveBlend(D2D1_PRIMITIVE_BLEND_SOURCE_OVER);
        }
        self.draw_images(&self.dc, frame, ImageLayer::BelowBackground);
        for (y, line) in lines() {
            let selection = selected(line);
            let background = |(col, cell): (usize, &Cell)| match &selection {
                Some(selection) if selection.contains(&col) => Some(theme.selection_background),
                _ => cell.bg,
            };
            let mut start = 0;
            let mut colors = line.cells.iter().enumerate().map(background).peekable();
            while let Some(background) = colors.next() {
                let mut end = start + 1;
                while colors.next_if_eq(&background).is_some() {
                    end += 1;
                }
                if let Some(background) = background {
                    let area = rect(
                        start as f32 * width,
                        y,
                        (end - start) as f32 * width,
                        height,
                    );
                    self.ink.fill(&self.dc, background, &area);
                }
                start = end;
            }
        }
        self.draw_images(&self.dc, frame, ImageLayer::BelowText);
        for (y, line) in lines() {
            let recolor = selected(line).map(|columns| (columns, theme.selection_foreground));
            unsafe {
                // Tall glyphs would otherwise leave pixels in rows that are not redrawn.
                self.dc.PushAxisAlignedClip(
                    &rect(0.0, y, grid_width, height),
                    D2D1_ANTIALIAS_MODE_ALIASED,
                );
                let result = self
                    .ink
                    .cells(&self.dc, &line.cells, (0.0, y), recolor.as_ref());
                self.dc.PopAxisAlignedClip();
                result?;
            }
        }
        Ok(())
    }

    fn compose(
        &mut self,
        dc: &ID2D1DeviceContext,
        frame: &Frame,
        options: &PaintOptions,
    ) -> Result<()> {
        let CellMetrics { width, height, .. } = self.metrics();
        let grid = rect(
            0.0,
            0.0,
            (u32::from(frame.cols) * width) as f32,
            (u32::from(frame.rows) * height) as f32,
        );
        unsafe {
            dc.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            dc.SetTextAntialiasMode(self.text_mode(options));
            if let Some(drawn) = &self.drawn {
                dc.SetPrimitiveBlend(D2D1_PRIMITIVE_BLEND_COPY);
                dc.DrawBitmap(
                    &drawn.rows,
                    Some(&grid),
                    1.0,
                    D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
                    None,
                    None,
                );
            }
            dc.SetPrimitiveBlend(D2D1_PRIMITIVE_BLEND_SOURCE_OVER);
            dc.PushAxisAlignedClip(&grid, D2D1_ANTIALIAS_MODE_ALIASED);
            self.draw_images(dc, frame, ImageLayer::AboveText);
            let composition = options
                .preedit
                .and_then(|preedit| Composition::new(frame, preedit));
            let result = match composition {
                Some(composition) => self.draw_composition(dc, frame, options.theme, &composition),
                None => self.draw_cursor(dc, frame, options),
            };
            dc.PopAxisAlignedClip();
            result
        }
    }

    fn draw_images(&self, dc: &ID2D1DeviceContext, frame: &Frame, layer: ImageLayer) {
        let metrics = self.metrics();
        for placement in frame.images.iter().filter(|image| image.layer == layer) {
            let Some(Some(bitmap)) = self.images.get(&placement.image) else {
                continue;
            };
            let x = placement.col as f32 * metrics.width as f32 + placement.offset_x as f32;
            let y = placement.row as f32 * metrics.height as f32 + placement.offset_y as f32;
            let source = placement.source;
            unsafe {
                dc.DrawBitmap(
                    bitmap,
                    Some(&rect(x, y, placement.width as f32, placement.height as f32)),
                    1.0,
                    D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                    Some(&rect(
                        source.x as f32,
                        source.y as f32,
                        source.width as f32,
                        source.height as f32,
                    )),
                    None,
                );
            }
        }
    }

    fn draw_cursor(
        &mut self,
        dc: &ID2D1DeviceContext,
        frame: &Frame,
        options: &PaintOptions,
    ) -> Result<()> {
        let cursor = frame.cursor;
        if !(cursor.visible && cursor.in_view && options.cursor_on) {
            return Ok(());
        }
        let metrics = self.metrics();
        let (width, height) = (metrics.width as f32, metrics.height as f32);
        let line = metrics.line as f32;
        let (x, y) = (
            f32::from(cursor.col) * width,
            f32::from(cursor.row) * height,
        );
        let span = if cursor.wide { 2.0 * width } else { width };
        let ink = cursor.color.unwrap_or(options.theme.cursor);
        let shape = match options.focused {
            true => options.cursor_shape_override.unwrap_or(cursor.shape),
            false => CursorShape::HollowBlock,
        };
        match shape {
            CursorShape::Block => {
                let block = rect(x, y, span, height);
                self.ink.fill(dc, ink, &block);
                let Some(cell) = frame.lines.get(usize::from(cursor.row)).and_then(|line| {
                    line.cells
                        .get(usize::from(cursor.col)..=usize::from(cursor.col))
                }) else {
                    return Ok(());
                };
                unsafe { dc.PushAxisAlignedClip(&block, D2D1_ANTIALIAS_MODE_ALIASED) };
                let recolor = (0..=0, options.theme.cursor_text);
                let result = self.ink.cells(dc, cell, (x, y), Some(&recolor));
                unsafe { dc.PopAxisAlignedClip() };
                return result;
            }
            CursorShape::HollowBlock => {
                for edge in [
                    rect(x, y, span, line),
                    rect(x, y + height - line, span, line),
                    rect(x, y, line, height),
                    rect(x + span - line, y, line, height),
                ] {
                    self.ink.fill(dc, ink, &edge);
                }
            }
            CursorShape::Bar => self.ink.fill(dc, ink, &rect(x, y, line, height)),
            CursorShape::Underline => {
                self.ink
                    .fill(dc, ink, &rect(x, y + height - 2.0 * line, span, 2.0 * line));
            }
        }
        Ok(())
    }

    fn draw_composition(
        &mut self,
        dc: &ID2D1DeviceContext,
        frame: &Frame,
        theme: &Theme,
        composition: &Composition,
    ) -> Result<()> {
        let metrics = self.metrics();
        let (width, height) = (metrics.width as f32, metrics.height as f32);
        let y = f32::from(frame.cursor.row) * height;
        let x = composition.col as f32 * width;
        let area = rect(x, y, composition.cells.len() as f32 * width, height);
        self.ink.fill(dc, frame.background, &area);
        self.ink.cells(dc, &composition.cells, (x, y), None)?;
        // At the right edge of the grid there is no next cell for the caret to stand in.
        let thickness = metrics.line as f32;
        let caret =
            (x + composition.caret as f32 * width).min(f32::from(frame.cols) * width - thickness);
        let caret_color = frame.cursor.color.unwrap_or(theme.cursor);
        self.ink
            .fill(dc, caret_color, &rect(caret, y, thickness, height));
        Ok(())
    }

    /// Colored fringes only come out right over a known background.
    fn text_mode(&self, options: &PaintOptions) -> D2D1_TEXT_ANTIALIAS_MODE {
        if self.smoothing == D2D1_TEXT_ANTIALIAS_MODE_CLEARTYPE && options.background_opacity < 1.0
        {
            D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE
        } else {
            self.smoothing
        }
    }
}

/// Draws the contents of cells.
struct Ink {
    text: Shaper,
    art: CellArt,
    brush: ID2D1SolidColorBrush,
    /// Reused while collecting characters that are shaped together.
    run: String,
}

/// Where the collected characters start and what they share.
type Run = (usize, Style, Rgb);

impl Ink {
    fn fill(&self, dc: &ID2D1DeviceContext, rgb: Rgb, area: &D2D_RECT_F) {
        unsafe {
            self.brush.SetColor(&color(rgb, 1.0));
            dc.FillRectangle(area, &self.brush);
        }
    }

    /// Everything but the background. `origin` is the top left of the first cell, and `recolor`
    /// replaces the color of some of the cells.
    fn cells(
        &mut self,
        dc: &ID2D1DeviceContext,
        cells: &[Cell],
        origin: (f32, f32),
        recolor: Option<&(RangeInclusive<usize>, Rgb)>,
    ) -> Result<()> {
        let width = self.text.metrics().width as f32;
        let recolored = |col: usize| match recolor {
            Some((columns, rgb)) if columns.contains(&col) => Some(*rgb),
            _ => None,
        };
        let count = |cell: &Cell| if cell.width == CellWidth::Wide { 2 } else { 1 };
        let area = |col: usize, cell: &Cell| Area {
            x: origin.0 + col as f32 * width,
            y: origin.1,
            width: count(cell) as f32 * width,
        };
        for (col, cell) in cells.iter().enumerate() {
            let plain = cell.underline == Underline::None && !cell.strikethrough && !cell.overline;
            if plain || cell.width == CellWidth::Spacer {
                continue;
            }
            let ink = recolored(col);
            let area = area(col, cell);
            let underline = ink.or(cell.underline_color).unwrap_or(cell.fg);
            self.art
                .underline(self.pen(dc, underline), cell.underline, area);
            let pen = self.pen(dc, ink.unwrap_or(cell.fg));
            if cell.strikethrough {
                self.art.strikethrough(pen, area);
            }
            if cell.overline {
                self.art.overline(pen, area);
            }
        }

        let mut run: Option<Run> = None;
        for (col, cell) in cells.iter().enumerate() {
            let ink = recolored(col).unwrap_or(cell.fg);
            let style = Style::of(cell);
            let joining = match cell.text {
                CellText::Char(c) if cell.width == CellWidth::Narrow => {
                    Some(c).filter(|&c| !boxdraw::covers(c) && self.text.joins_run(c))
                }
                _ => None,
            };
            if let Some(started) = run
                && (joining.is_none() || (started.1, started.2) != (style, ink))
            {
                self.flush(dc, origin, started)?;
                run = None;
            }
            if let Some(c) = joining {
                run.get_or_insert((col, style, ink));
                self.run.push(c);
                continue;
            }
            let mut buffer = [0; 4];
            let cluster = match &cell.text {
                CellText::Char(c) if boxdraw::covers(*c) => {
                    self.art.draw(self.pen(dc, ink), *c, area(col, cell));
                    continue;
                }
                CellText::Char(c) if !c.is_whitespace() => &*c.encode_utf8(&mut buffer),
                CellText::Cluster(cluster) => cluster,
                _ => continue,
            };
            let fit = Fit::Cluster { cells: count(cell) };
            let shaped = self.text.shape(cluster, style, fit)?;
            let x = origin.0 + col as f32 * width + shaped.shift;
            self.draw_text(dc, &shaped.layout, (x, origin.1), ink);
        }
        match run {
            Some(started) => self.flush(dc, origin, started),
            None => Ok(()),
        }
    }

    fn flush(&mut self, dc: &ID2D1DeviceContext, origin: (f32, f32), run: Run) -> Result<()> {
        let (col, style, ink) = run;
        let shaped = self.text.shape(&self.run, style, Fit::Run)?;
        self.run.clear();
        let x = origin.0 + (col as u32 * self.text.metrics().width) as f32;
        self.draw_text(dc, &shaped.layout, (x, origin.1), ink);
        Ok(())
    }

    fn draw_text(
        &self,
        dc: &ID2D1DeviceContext,
        layout: &IDWriteTextLayout,
        (x, y): (f32, f32),
        ink: Rgb,
    ) {
        unsafe {
            dc.DrawTextLayout(
                Vector2 { x, y },
                layout,
                self.pen(dc, ink).brush,
                D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
            );
        }
    }

    fn pen<'a>(&'a self, dc: &'a ID2D1DeviceContext, rgb: Rgb) -> Pen<'a> {
        unsafe { self.brush.SetColor(&color(rgb, 1.0)) };
        Pen {
            dc,
            brush: &self.brush,
        }
    }
}

/// Selected columns, widened so that a wide character is never half selected.
fn selected(line: &Line) -> Option<RangeInclusive<usize>> {
    let (first, last) = line.selection?;
    let width = |col: u16| line.cells.get(usize::from(col)).map(|cell| cell.width);
    let first = match width(first) {
        Some(CellWidth::Spacer) => first.saturating_sub(1),
        _ => first,
    };
    let last = match width(last) {
        Some(CellWidth::Wide) => last + 1,
        _ => last,
    };
    Some(first.into()..=last.into())
}

/// Text being composed, laid out in cells.
struct Composition {
    /// Column of the first cell. Negative when the text is wider than the grid.
    col: i32,
    cells: Vec<Cell>,
    /// Cells before the caret.
    caret: usize,
}

impl Composition {
    /// `None` when there is nothing to draw or nowhere to draw it.
    fn new(frame: &Frame, preedit: &Preedit) -> Option<Self> {
        if preedit.text.is_empty() || !frame.cursor.in_view {
            return None;
        }
        let mut cells: Vec<Cell> = Vec::new();
        let mut caret = None;
        for (index, c) in preedit.text.chars().enumerate() {
            if index == preedit.caret {
                caret = Some(cells.len());
            }
            let width = cell_count(c);
            let base = cells
                .iter()
                .rposition(|cell| cell.width != CellWidth::Spacer);
            if width == 0
                && let Some(base) = base
            {
                let cluster = match &cells[base].text {
                    CellText::Empty => c.to_string(),
                    CellText::Char(first) => format!("{first}{c}"),
                    CellText::Cluster(cluster) => format!("{cluster}{c}"),
                };
                cells[base].text = CellText::Cluster(cluster.into());
                continue;
            }
            let cell = Cell {
                text: CellText::Char(c),
                fg: frame.foreground,
                underline: Underline::Single,
                ..Default::default()
            };
            if width == 2 {
                cells.push(Cell {
                    width: CellWidth::Wide,
                    ..cell
                });
                cells.push(Cell {
                    width: CellWidth::Spacer,
                    ..Default::default()
                });
            } else {
                cells.push(cell);
            }
        }
        let caret = caret.unwrap_or(cells.len());
        let (cols, length) = (i32::from(frame.cols), cells.len() as i32);
        let col = if length <= cols {
            i32::from(frame.cursor.col).min(cols - length)
        } else {
            (cols - 1 - caret as i32).min(0)
        };
        Some(Self { col, cells, caret })
    }
}

/// Cells a character takes in text that did not go through the terminal, which only happens for
/// what an input method composes.
fn cell_count(c: char) -> u32 {
    match c {
        // Combining marks, the vowels and finals of conjoining Hangul, joiners, and selectors.
        '\u{300}'..='\u{36F}'
        | '\u{1160}'..='\u{11FF}'
        | '\u{200B}'..='\u{200D}'
        | '\u{3099}'..='\u{309A}'
        | '\u{D7B0}'..='\u{D7FF}'
        | '\u{FE00}'..='\u{FE0F}' => 0,
        '\u{1100}'..='\u{115F}'
        | '\u{2E80}'..='\u{303E}'
        | '\u{3041}'..='\u{A4CF}'
        | '\u{A960}'..='\u{A97F}'
        | '\u{AC00}'..='\u{D7A3}'
        | '\u{F900}'..='\u{FAFF}'
        | '\u{FE30}'..='\u{FE6F}'
        | '\u{FF01}'..='\u{FF60}'
        | '\u{FFE0}'..='\u{FFE6}'
        | '\u{1F300}'..='\u{1FAFF}'
        | '\u{20000}'..='\u{3FFFD}' => 2,
        _ => 1,
    }
}

fn system_smoothing() -> D2D1_TEXT_ANTIALIAS_MODE {
    let (mut enabled, mut kind) = (BOOL::default(), 0u32);
    unsafe {
        // On failure the values stay zero, which means no smoothing. That does not happen on any
        // Windows that has Direct2D.
        let _ = SystemParametersInfoW(
            SPI_GETFONTSMOOTHING,
            0,
            Some((&raw mut enabled).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
        let _ = SystemParametersInfoW(
            SPI_GETFONTSMOOTHINGTYPE,
            0,
            Some((&raw mut kind).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
    }
    match (enabled.as_bool(), kind) {
        (false, _) => D2D1_TEXT_ANTIALIAS_MODE_ALIASED,
        (true, FE_FONTSMOOTHINGCLEARTYPE) => D2D1_TEXT_ANTIALIAS_MODE_CLEARTYPE,
        (true, _) => D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
    }
}
