//! Lines, blocks, and other shapes that must fill the cell exactly. Fonts leave gaps between cells
//! as soon as the cell is not the size they were drawn for.

use super::rect;
use super::text::CellMetrics;
use crate::model::Underline;
use windows::Foundation::Numerics::{Matrix3x2, Vector2};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D1_BEZIER_SEGMENT, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_BEGIN_HOLLOW,
    D2D1_FIGURE_END_CLOSED, D2D1_FIGURE_END_OPEN,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_ALIASED, D2D1_ELLIPSE, ID2D1DeviceContext, ID2D1Geometry,
    ID2D1GeometrySink, ID2D1PathGeometry, ID2D1SolidColorBrush,
};
use windows::core::{Interface, Result};

const NONE: u16 = 0;
const HEAVY: u16 = 2;
const DOUBLE: u16 = 3;

/// U+2500 to U+257F as four hexadecimal digits: the weight of the line toward the left, right, top,
/// and bottom edge. Dashed lines are listed as solid ones, arcs and diagonals as nothing.
#[rustfmt::skip]
const ARMS: [u16; 128] = [
    0x1100, 0x2200, 0x0011, 0x0022, 0x1100, 0x2200, 0x0011, 0x0022, // ─━│┃┄┅┆┇
    0x1100, 0x2200, 0x0011, 0x0022, 0x0101, 0x0201, 0x0102, 0x0202, // ┈┉┊┋┌┍┎┏
    0x1001, 0x2001, 0x1002, 0x2002, 0x0110, 0x0210, 0x0120, 0x0220, // ┐┑┒┓└┕┖┗
    0x1010, 0x2010, 0x1020, 0x2020, 0x0111, 0x0211, 0x0121, 0x0112, // ┘┙┚┛├┝┞┟
    0x0122, 0x0221, 0x0212, 0x0222, 0x1011, 0x2011, 0x1021, 0x1012, // ┠┡┢┣┤┥┦┧
    0x1022, 0x2021, 0x2012, 0x2022, 0x1101, 0x2101, 0x1201, 0x2201, // ┨┩┪┫┬┭┮┯
    0x1102, 0x2102, 0x1202, 0x2202, 0x1110, 0x2110, 0x1210, 0x2210, // ┰┱┲┳┴┵┶┷
    0x1120, 0x2120, 0x1220, 0x2220, 0x1111, 0x2111, 0x1211, 0x2211, // ┸┹┺┻┼┽┾┿
    0x1121, 0x1112, 0x1122, 0x2121, 0x1221, 0x2112, 0x1212, 0x2221, // ╀╁╂╃╄╅╆╇
    0x2212, 0x2122, 0x1222, 0x2222, 0x1100, 0x2200, 0x0011, 0x0022, // ╈╉╊╋╌╍╎╏
    0x3300, 0x0033, 0x0301, 0x0103, 0x0303, 0x3001, 0x1003, 0x3003, // ═║╒╓╔╕╖╗
    0x0310, 0x0130, 0x0330, 0x3010, 0x1030, 0x3030, 0x0311, 0x0133, // ╘╙╚╛╜╝╞╟
    0x0333, 0x3011, 0x1033, 0x3033, 0x3301, 0x1103, 0x3303, 0x3310, // ╠╡╢╣╤╥╦╧
    0x1130, 0x3330, 0x3311, 0x1133, 0x3333, 0x0000, 0x0000, 0x0000, // ╨╩╪╫╬╭╮╯
    0x0000, 0x0000, 0x0000, 0x0000, 0x1000, 0x0010, 0x0100, 0x0001, // ╰╱╲╳╴╵╶╷
    0x2000, 0x0020, 0x0200, 0x0002, 0x1200, 0x0012, 0x2100, 0x0021, // ╸╹╺╻╼╽╾╿
];

/// Where one line lies across its cell, from and to.
type Span = (i32, i32);

pub(super) fn covers(c: char) -> bool {
    matches!(c, '\u{2500}'..='\u{259F}' | '\u{2800}'..='\u{28FF}' | '\u{E0B0}'..='\u{E0B7}')
}

/// Draws shapes for one cell size.
pub(super) struct CellArt {
    metrics: CellMetrics,
    /// Fills the cell, pointing right.
    triangle: ID2D1Geometry,
    /// One period of a curly underline, as wide as a cell.
    wave: ID2D1Geometry,
}

/// The cell or pair of cells a shape goes in.
#[derive(Clone, Copy)]
pub(super) struct Area {
    pub x: f32,
    pub y: f32,
    pub width: f32,
}

/// What to draw with. The brush already has its color.
#[derive(Clone, Copy)]
pub(super) struct Pen<'a> {
    pub dc: &'a ID2D1DeviceContext,
    pub brush: &'a ID2D1SolidColorBrush,
}

impl Pen<'_> {
    fn fill(self, x: f32, y: f32, width: f32, height: f32) {
        unsafe {
            self.dc
                .FillRectangle(&rect(x, y, width, height), self.brush)
        };
    }

    /// Draws with the origin moved to `x` and `y`, and `mirror` flipping left and right.
    fn at(self, x: f32, y: f32, mirror: bool, draw: impl FnOnce()) {
        let mut before = Matrix3x2::default();
        let local = Matrix3x2 {
            m11: if mirror { -1.0 } else { 1.0 },
            m12: 0.0,
            m21: 0.0,
            m22: 1.0,
            m31: x,
            m32: y,
        };
        unsafe {
            self.dc.GetTransform(&mut before);
            self.dc.SetTransform(&(local * before));
            draw();
            self.dc.SetTransform(&before);
        }
    }

    fn clipped(self, area: D2D_RECT_F, draw: impl FnOnce()) {
        unsafe {
            self.dc
                .PushAxisAlignedClip(&area, D2D1_ANTIALIAS_MODE_ALIASED);
            draw();
            self.dc.PopAxisAlignedClip();
        }
    }
}

impl CellArt {
    pub fn new(dc: &ID2D1DeviceContext, metrics: CellMetrics) -> Result<Self> {
        let (width, height) = (metrics.width as f32, metrics.height as f32);
        let triangle = geometry(dc, |sink| unsafe {
            sink.BeginFigure(Vector2::default(), D2D1_FIGURE_BEGIN_FILLED);
            sink.AddLine(point(width, height / 2.0));
            sink.AddLine(point(0.0, height));
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        })?;
        // It starts and ends level at a crest, so the waves of neighboring cells join smoothly.
        let depth = wave_depth(&metrics);
        let half = width / 2.0;
        let wave = geometry(dc, |sink| unsafe {
            sink.BeginFigure(Vector2::default(), D2D1_FIGURE_BEGIN_HOLLOW);
            for (start, from, to) in [(0.0, 0.0, depth), (half, depth, 0.0)] {
                sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                    point1: point(start + half * 0.4, from),
                    point2: point(start + half * 0.6, to),
                    point3: point(start + half, to),
                });
            }
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
        })?;
        Ok(Self {
            metrics,
            triangle,
            wave,
        })
    }

    pub fn underline(&self, pen: Pen, kind: Underline, area: Area) {
        let line = self.metrics.line as f32;
        let bottom = self.metrics.height as f32 - line;
        let top = self.metrics.underline as f32;
        let Area { x, y, width } = area;
        match kind {
            Underline::None => {}
            Underline::Single => pen.fill(x, y + top, width, line),
            Underline::Double => {
                let first = top.min(bottom - 2.0 * line);
                pen.fill(x, y + first, width, line);
                pen.fill(x, y + first + 2.0 * line, width, line);
            }
            Underline::Dotted => {
                for (start, end) in dashes(width, (width / (2.0 * line)).round().max(1.0), line) {
                    pen.fill(x + start, y + top, end - start, line);
                }
            }
            Underline::Dashed => {
                let gap = (width / 3.0).round();
                for (start, end) in dashes(width, 1.0, gap) {
                    pen.fill(x + start, y + top, end - start, line);
                }
            }
            Underline::Curly => {
                let cell = self.metrics.width as f32;
                let crest = top.min(bottom - wave_depth(&self.metrics)) + line / 2.0;
                for index in 0..(width / cell) as u32 {
                    pen.at(x + index as f32 * cell, y + crest, false, || unsafe {
                        pen.dc.DrawGeometry(&self.wave, pen.brush, line, None);
                    });
                }
            }
        }
    }

    pub fn strikethrough(&self, pen: Pen, area: Area) {
        let y = area.y + self.metrics.strikethrough as f32;
        pen.fill(area.x, y, area.width, self.metrics.line as f32);
    }

    pub fn overline(&self, pen: Pen, area: Area) {
        pen.fill(area.x, area.y, area.width, self.metrics.line as f32);
    }

    /// `c` must be one that [`covers`] accepts.
    pub fn draw(&self, pen: Pen, c: char, area: Area) {
        let code = u32::from(c);
        match c {
            '\u{256D}'..='\u{2570}' => self.arc(pen, code, area),
            '\u{2571}'..='\u{2573}' => self.diagonals(pen, code, area),
            '\u{2500}'..='\u{257F}' => self.lines(pen, code, area),
            '\u{2580}'..='\u{259F}' => self.block(pen, code, area),
            '\u{2800}'..='\u{28FF}' => self.braille(pen, code, area),
            _ => self.separator(pen, code, area),
        }
    }

    fn lines(&self, pen: Pen, code: u32, area: Area) {
        let (width, height) = (area.width as i32, self.metrics.height as i32);
        let line = self.metrics.line as i32;
        let packed = ARMS[(code - 0x2500) as usize];
        let arms = [12, 8, 4, 0].map(|shift| packed >> shift & 0xF);
        let dashes_per_cell = match code {
            0x2504..=0x2507 => 3.0,
            0x2508..=0x250B => 4.0,
            0x254C..=0x254F => 2.0,
            _ => 0.0,
        };
        if dashes_per_cell > 0.0 {
            let horizontal = arms[0] != NONE;
            let (along, across) = if horizontal {
                (area.width, height)
            } else {
                (height as f32, width)
            };
            let gap = (along / (dashes_per_cell * 3.0)).round().max(1.0);
            let (from, to) = rails(arms[0].max(arms[2]), across, line)[0];
            let (from, thickness) = (from as f32, (to - from) as f32);
            for (start, end) in dashes(along, dashes_per_cell, gap) {
                if horizontal {
                    pen.fill(area.x + start, area.y + from, end - start, thickness);
                } else {
                    pen.fill(area.x + from, area.y + start, thickness, end - start);
                }
            }
            return;
        }
        for (index, &arm) in arms.iter().enumerate().filter(|&(_, &arm)| arm != NONE) {
            let horizontal = index < 2;
            let toward_start = index % 2 == 0;
            let (crossing, along, across) = if horizontal {
                ([arms[2], arms[3]], width, height)
            } else {
                ([arms[0], arms[1]], height, width)
            };
            let opposite = arms[index ^ 1];
            let rail_count = if arm == DOUBLE { 2 } else { 1 };
            for (side, across) in rails(arm, across, line)
                .into_iter()
                .enumerate()
                .take(rail_count)
            {
                // A double line opens where another double line leaves it, and a single line stops at
                // the outside of a double one unless it crosses. Everything else meets the far edge
                // of the lines it touches, so corners are filled.
                let opens = if arm == DOUBLE {
                    crossing[side] == DOUBLE
                } else {
                    crossing == [DOUBLE; 2] && opposite == NONE
                };
                let stop = stop(crossing, along, line, toward_start, opens);
                let (from, to) = if toward_start {
                    (0, stop)
                } else {
                    (stop, along)
                };
                let (x, y) = if horizontal {
                    ((from, to), across)
                } else {
                    (across, (from, to))
                };
                pen.fill(
                    area.x + x.0 as f32,
                    area.y + y.0 as f32,
                    (x.1 - x.0) as f32,
                    (y.1 - y.0) as f32,
                );
            }
        }
    }

    fn arc(&self, pen: Pen, code: u32, area: Area) {
        let height = self.metrics.height as f32;
        let line = self.metrics.line as f32;
        let middle = |size: f32| rails(1, size as i32, line as i32)[0].0 as f32;
        let (left, top) = (middle(area.width), middle(height));
        let (center_x, center_y) = (left + line / 2.0, top + line / 2.0);
        // Measuring from the nearest edge makes the curve end on a whole pixel, and the pixel before
        // the edge stays straight so that it meets the line in the next cell.
        let radius = (center_x
            .min(area.width - center_x)
            .min(center_y)
            .min(height - center_y)
            - 1.0)
            .max(0.0);
        let toward_right = matches!(code, 0x256D | 0x2570);
        let toward_bottom = matches!(code, 0x256D | 0x256E);
        // Along one axis: the ellipse center, the part the curve fills, and the straight rest.
        let axis = |center: f32, size: f32, forward: bool| {
            if forward {
                let end = center + radius;
                (end, (center - line, end), (end, size))
            } else {
                let end = center - radius;
                (end, (end, center + line), (0.0, end))
            }
        };
        let (x, curve_x, rest_x) = axis(center_x, area.width, toward_right);
        let (y, curve_y, rest_y) = axis(center_y, height, toward_bottom);
        let ellipse = D2D1_ELLIPSE {
            point: point(area.x + x, area.y + y),
            radiusX: radius,
            radiusY: radius,
        };
        let clip = rect(
            area.x + curve_x.0,
            area.y + curve_y.0,
            curve_x.1 - curve_x.0,
            curve_y.1 - curve_y.0,
        );
        pen.clipped(clip, || unsafe {
            pen.dc.DrawEllipse(&ellipse, pen.brush, line, None);
        });
        pen.fill(area.x + rest_x.0, area.y + top, rest_x.1 - rest_x.0, line);
        pen.fill(area.x + left, area.y + rest_y.0, line, rest_y.1 - rest_y.0);
    }

    fn diagonals(&self, pen: Pen, code: u32, area: Area) {
        let height = self.metrics.height as f32;
        let line = self.metrics.line as f32;
        let (left, right) = (area.x, area.x + area.width);
        let (top, bottom) = (area.y, area.y + height);
        pen.clipped(rect(area.x, area.y, area.width, height), || {
            if code != 0x2572 {
                self.stroke(pen, (left, bottom), (right, top), line);
            }
            if code != 0x2571 {
                self.stroke(pen, (left, top), (right, bottom), line);
            }
        });
    }

    /// Runs past both ends, so the clip and not the line decides where it stops.
    fn stroke(&self, pen: Pen, from: (f32, f32), to: (f32, f32), line: f32) {
        let (x, y) = ((to.0 - from.0) * 0.2, (to.1 - from.1) * 0.2);
        unsafe {
            pen.dc.DrawLine(
                point(from.0 - x, from.1 - y),
                point(to.0 + x, to.1 + y),
                pen.brush,
                line,
                None,
            );
        }
    }

    fn block(&self, pen: Pen, code: u32, area: Area) {
        let (width, height) = (area.width, self.metrics.height as f32);
        let eighths = |size: f32, count: u32| (size * count as f32 / 8.0).round();
        // From, to, in eighths of the cell.
        let part = |x: (u32, u32), y: (u32, u32)| {
            let (left, right) = (eighths(width, x.0), eighths(width, x.1));
            let (top, bottom) = (eighths(height, y.0), eighths(height, y.1));
            pen.fill(area.x + left, area.y + top, right - left, bottom - top);
        };
        const ALL: (u32, u32) = (0, 8);
        const FIRST: (u32, u32) = (0, 4);
        const SECOND: (u32, u32) = (4, 8);
        match code {
            0x2580 => part(ALL, FIRST),
            0x2581..=0x2588 => part(ALL, (0x2588 - code, 8)),
            0x2589..=0x258F => part((0, 0x2590 - code), ALL),
            0x2590 => part(SECOND, ALL),
            0x2591..=0x2593 => unsafe {
                pen.brush.SetOpacity((code - 0x2590) as f32 / 4.0);
                part(ALL, ALL);
                pen.brush.SetOpacity(1.0);
            },
            0x2594 => part(ALL, (0, 1)),
            0x2595 => part((7, 8), ALL),
            _ => {
                // Bits: top left, top right, bottom left, bottom right.
                const QUADRANTS: [u8; 10] = [
                    0b0010, 0b0001, 0b1000, 0b1011, 0b1001, 0b1110, 0b1101, 0b0100, 0b0110, 0b0111,
                ];
                let quadrants = QUADRANTS[(code - 0x2596) as usize];
                for (bit, x, y) in [
                    (0b1000, FIRST, FIRST),
                    (0b0100, SECOND, FIRST),
                    (0b0010, FIRST, SECOND),
                    (0b0001, SECOND, SECOND),
                ] {
                    if quadrants & bit != 0 {
                        part(x, y);
                    }
                }
            }
        }
    }

    fn braille(&self, pen: Pen, code: u32, area: Area) {
        let height = self.metrics.height as f32;
        let size = (area.width / 4.0).min(height / 8.0).round().max(1.0);
        let place = |length: f32, index: u32, count: f32| {
            let pitch = length / count;
            ((index as f32 + 0.5) * pitch - size / 2.0).round()
        };
        for bit in (0..8).filter(|bit| code >> bit & 1 != 0) {
            let (column, row) = match bit {
                0..=5 => (bit / 3, bit % 3),
                _ => (bit - 6, 3),
            };
            pen.fill(
                area.x + place(area.width, column, 2.0),
                area.y + place(height, row, 4.0),
                size,
                size,
            );
        }
    }

    fn separator(&self, pen: Pen, code: u32, area: Area) {
        let height = self.metrics.height as f32;
        let line = self.metrics.line as f32;
        let mirror = matches!(code, 0xE0B2 | 0xE0B3 | 0xE0B6 | 0xE0B7);
        let x = if mirror { area.x + area.width } else { area.x };
        pen.clipped(rect(area.x, area.y, area.width, height), || {
            pen.at(x, area.y, mirror, || unsafe {
                // The outline is moved in by half its thickness, so the tip is not cut off.
                let inset = line / 2.0;
                match code {
                    0xE0B0 | 0xE0B2 => pen.dc.FillGeometry(&self.triangle, pen.brush, None),
                    0xE0B1 | 0xE0B3 => {
                        let tip = point(area.width - inset, height / 2.0);
                        for y in [0.0, height] {
                            pen.dc.DrawLine(point(0.0, y), tip, pen.brush, line, None);
                        }
                    }
                    0xE0B4 | 0xE0B6 => pen.dc.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: point(0.0, height / 2.0),
                            radiusX: area.width,
                            radiusY: height / 2.0,
                        },
                        pen.brush,
                    ),
                    _ => pen.dc.DrawEllipse(
                        &D2D1_ELLIPSE {
                            point: point(0.0, height / 2.0),
                            radiusX: area.width - inset,
                            radiusY: height / 2.0 - inset,
                        },
                        pen.brush,
                        line,
                        None,
                    ),
                }
            });
        });
    }
}

/// The lines that make up a stroke of this weight across a cell of `size` pixels. Only a double
/// stroke has two different ones, and no stroke is an empty line in the middle.
fn rails(weight: u16, size: i32, line: i32) -> [Span; 2] {
    let centered = |thickness: i32| (size - thickness) / 2;
    match weight {
        NONE => [(size / 2, size / 2); 2],
        DOUBLE => {
            let first = centered(3 * line);
            let second = first + 2 * line;
            [(first, first + line), (second, second + line)]
        }
        _ => {
            let thickness = if weight == HEAVY { 2 * line } else { line };
            let start = centered(thickness);
            [(start, start + thickness); 2]
        }
    }
}

/// Where a line that comes from an edge ends, given the lines that cross it.
fn stop(crossing: [u16; 2], size: i32, line: i32, toward_start: bool, near: bool) -> i32 {
    let weights = match crossing {
        [NONE, NONE] => &crossing[..1],
        [NONE, _] => &crossing[1..],
        [_, NONE] => &crossing[..1],
        _ => &crossing[..],
    };
    let spans = weights.iter().flat_map(|&weight| rails(weight, size, line));
    match (toward_start, near) {
        (true, true) => spans.map(|span| span.1).min(),
        (true, false) => spans.map(|span| span.1).max(),
        (false, true) => spans.map(|span| span.0).max(),
        (false, false) => spans.map(|span| span.0).min(),
    }
    .expect("there is always a span")
}

/// `count` dashes with equal gaps that repeat without a seam in the next cell.
fn dashes(length: f32, count: f32, gap: f32) -> impl Iterator<Item = (f32, f32)> {
    (0..count as u32).map(move |index| {
        let edge = |index: u32| (index as f32 * length / count).round();
        let before = (gap / 2.0).floor();
        (edge(index) + before, edge(index + 1) - (gap - before))
    })
}

fn wave_depth(metrics: &CellMetrics) -> f32 {
    metrics.line as f32 * 1.5
}

fn point(x: f32, y: f32) -> Vector2 {
    Vector2 { x, y }
}

fn geometry(
    dc: &ID2D1DeviceContext,
    draw: impl FnOnce(&ID2D1GeometrySink),
) -> Result<ID2D1Geometry> {
    unsafe {
        let path: ID2D1PathGeometry = dc.GetFactory()?.CreatePathGeometry()?;
        let sink = path.Open()?;
        draw(&sink);
        sink.Close()?;
        path.cast()
    }
}
