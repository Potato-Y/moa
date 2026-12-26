//! What floats over the terminal for a moment: scroll thumbs, banner, drop hint, tooltip.

use super::{
    Banner, BannerKind, DropHint, Id, RectF, SizeF,
    draw::{Align, Canvas, Icon, Text, Type},
    strings::Strings,
};
use windows::core::Result;

const THUMB_HIT: f32 = 14.0;
const THUMB_LEAST: f32 = 32.0;
const BANNER_MAX: f32 = 460.0;
const BANNER_MARGIN: f32 = 16.0;
const BANNER_ICON: f32 = 28.0;

/// The thumb of a view `len` tall at `offset` in `total`, along the right edge of `area`. As wide
/// as it is to the pointer. `None` when everything is in view.
pub fn thumb(area: RectF, total: f32, offset: f32, len: f32) -> Option<RectF> {
    if total <= len || area.height <= THUMB_LEAST {
        return None;
    }
    let height = (area.height * len / total).max(THUMB_LEAST);
    let y = area.y + (area.height - height) * (offset / (total - len)).clamp(0.0, 1.0);
    let x = area.right() - THUMB_HIT;
    Some(RectF::new(x, y, THUMB_HIT, height))
}

/// How far into the content a thumb whose top is at `y` goes, from 0 to 1.
pub fn thumb_share(area: RectF, thumb: RectF, y: f32) -> f32 {
    ((y - area.y) / (area.height - thumb.height)).clamp(0.0, 1.0)
}

pub fn paint_thumb(canvas: &mut Canvas, id: Id, rect: RectF, held: bool) {
    let hover = canvas.hovered(id, 0);
    let grown = if held { 1.0 } else { hover };
    let width = 4.0 + 3.0 * grown;
    let line = RectF {
        x: rect.right() - 3.0 - width,
        width,
        ..rect
    };
    canvas.fill(line, width / 2.0, canvas.colors.thumb);
}

pub struct BannerLayout {
    pub frame: RectF,
    pub text: RectF,
    pub buttons: Vec<RectF>,
}

impl BannerLayout {
    /// `area` is the part of the window the banner may cover.
    pub fn new(text: &Text, banner: &Banner, area: RectF) -> Self {
        let widths = banner
            .buttons
            .iter()
            .map(|(label, _)| text.width(label, Type::SmallStrong) + 24.0);
        let widths: Vec<f32> = widths.collect();
        let icon = match banner.kind {
            BannerKind::Info | BannerKind::Question => 0.0,
            BannerKind::Problem => BANNER_ICON,
        };
        let row = widths.iter().map(|width| width + 6.0).sum::<f32>();
        let widest = BANNER_MAX.min(area.width - 2.0 * BANNER_MARGIN);
        let one_line = text.width(&banner.text, Type::Body);
        let beside = widest - 16.0 - icon - row - 8.0;
        // Beside long buttons the text would be a narrow column.
        let below = beside < one_line.min(widest / 2.0);
        let right = if widths.is_empty() || below {
            16.0
        } else {
            row + 8.0
        };
        let around = 16.0 + icon + right;
        let width = if below {
            widest - around
        } else {
            one_line.min(widest - around)
        };
        let around_height = if below { 54.0 } else { 22.0 };
        let height = text.height(&banner.text, Type::Body, width);
        let height = height.min(area.height - 2.0 * BANNER_MARGIN - around_height);
        let size = SizeF {
            width: width + around,
            height: height + around_height,
        };
        let frame = RectF::new(
            (area.center().0 - size.width / 2.0).round(),
            area.bottom() - BANNER_MARGIN - size.height,
            size.width,
            size.height,
        );
        let mut x = frame.right() - row;
        let y = if below {
            frame.bottom() - 35.0
        } else {
            frame.center().1 - 14.0
        };
        let buttons = widths.into_iter().map(|width| {
            let rect = RectF::new(x, y, width, 28.0);
            x += width + 6.0;
            rect
        });
        Self {
            frame,
            text: RectF::new(frame.x + 16.0 + icon, frame.y + 11.0, width, height),
            buttons: buttons.collect(),
        }
    }

    pub fn paint(&self, canvas: &mut Canvas, banner: &Banner) -> Result<()> {
        let colors = canvas.colors.clone();
        canvas.raise(self.frame, 12.0, 20.0);
        if banner.kind == BannerKind::Problem {
            let center = (self.frame.x + 24.0, self.text.y + Type::Body.line() / 2.0);
            canvas.icon(Icon::Alert, center, colors.link)?;
        }
        canvas.write_wrapped(&banner.text, Type::Body, self.text, colors.text)?;
        let buttons = self.buttons.iter().zip(&banner.buttons);
        for (index, (&rect, (label, _))) in buttons.enumerate() {
            let hover = canvas.hovered(Id::BannerButton(index), 0);
            canvas.fill(rect, 6.0, colors.control.mix(colors.control_hover, hover));
            if colors.outlined {
                canvas.outline(rect, 6.0, colors.hairline, 1.0);
            }
            canvas.write(label, Type::SmallStrong, rect, Align::Center, colors.link)?;
        }
        Ok(())
    }
}

pub fn paint_drop_hint(
    canvas: &mut Canvas,
    hint: DropHint,
    area: RectF,
    strings: &Strings,
) -> Result<()> {
    let colors = canvas.colors.clone();
    let label = match hint {
        DropHint::ImportTheme => strings.drop_import,
        DropHint::PastePath => strings.drop_paste,
    };
    let edge = area.inset(4.0, 4.0);
    canvas.faded(0.12, |canvas| {
        canvas.fill(edge, 12.0, colors.accent);
        Ok(())
    })?;
    canvas.outline(edge, 12.0, colors.accent, 2.0);
    let width = (canvas.text.width(label, Type::Strong) + 40.0).min(area.width - 24.0);
    let (x, y) = area.center();
    let pill = RectF::new((x - width / 2.0).round(), (y - 20.0).round(), width, 40.0);
    canvas.raise(pill, 12.0, 20.0);
    let text = pill.inset(12.0, 0.0);
    canvas.write(label, Type::Strong, text, Align::Center, colors.text)
}

/// What a tooltip says, and the keys that do the same.
pub struct Tip {
    pub text: String,
    pub keys: String,
}

impl Tip {
    /// Under `target`, or above it at the bottom of the window.
    pub fn place(&self, text: &Text, target: RectF, size: SizeF) -> RectF {
        let mut width = text.width(&self.text, Type::Small) + 20.0;
        if !self.keys.is_empty() {
            width += text.width(&self.keys, Type::Small) + 12.0;
        }
        let width = width.min(size.width - 16.0);
        let x = target.center().0 - width / 2.0;
        let x = x.min(size.width - 8.0 - width).max(8.0).round();
        let below = target.bottom() + 6.0;
        let y = if below + 28.0 > size.height {
            target.y - 34.0
        } else {
            below
        };
        RectF::new(x, y, width, 28.0)
    }

    pub fn paint(&self, canvas: &mut Canvas, rect: RectF) -> Result<()> {
        let colors = canvas.colors.clone();
        canvas.raise(rect, 8.0, 12.0);
        let inner = rect.inset(10.0, 0.0);
        let keys = canvas.text.width(&self.keys, Type::Small);
        canvas.write(&self.keys, Type::Small, inner, Align::Right, colors.quiet)?;
        let (text, _) = inner.split_right(if keys > 0.0 { keys + 12.0 } else { 0.0 });
        canvas.write(&self.text, Type::Small, text, Align::Left, colors.text)
    }
}
