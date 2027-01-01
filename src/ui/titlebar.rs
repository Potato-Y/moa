//! The title bar with its tabs.

use super::{
    Id, RectF, SizeF, UiModel,
    draw::{Align, Canvas, Icon, Text, Type},
};
use windows::core::Result;

const HEIGHT: f32 = 32.0;
const BUTTON: f32 = 28.0;
const MARGIN: f32 = 8.0;
const GAP: f32 = 4.0;
const TAB_MAX: f32 = 220.0;
const TAB_MIN: f32 = 80.0;
/// Left free next to the tabs, so a full title bar can still be dragged.
const GRIP: f32 = 24.0;
/// How far an overflowing row of tabs fades out at its ends.
const FADE: f32 = 12.0;
const PEEK: f32 = 24.0;
/// The room before and after the title of a tab.
const TITLE_ROOM: (f32, f32) = (12.0, 10.0);

pub struct TitleBar {
    pub rect: RectF,
    /// Where tabs show.
    pub strip: RectF,
    /// One per tab, already scrolled. Empty with a single tab, which has only a title.
    pub tabs: Vec<RectF>,
    pub max_scroll: f32,
    pub new_tab: RectF,
    pub more: RectF,
}

/// A tab that is opening or closing.
#[derive(Clone, Copy)]
pub struct Growing {
    pub index: usize,
    /// Its share of a full tab.
    pub share: f32,
    /// A closing tab is not in the model any more and leaves only a gap.
    pub closing: bool,
}

pub fn height(model: &UiModel) -> f32 {
    if model.window.full_screen {
        0.0
    } else {
        (HEIGHT + model.window.overhang).max(model.window.caption_buttons.height)
    }
}

impl TitleBar {
    pub fn new(size: SizeF, model: &UiModel, scroll: f32, growing: Option<Growing>) -> Self {
        let rect = RectF::new(0.0, 0.0, size.width, height(model));
        let y = (rect.height + model.window.overhang - BUTTON) / 2.0;
        let end = size.width - model.window.caption_buttons.width - GAP;
        let more = RectF::new(end - BUTTON, y, BUTTON, BUTTON);
        let new_tab = more.shift(-BUTTON, 0.0);
        let strip = RectF::new(MARGIN, y, (new_tab.x - GRIP - MARGIN).max(0.0), BUTTON);

        let count = model.tabs.len();
        let mut tabs = Vec::new();
        let mut max_scroll = 0.0;
        if count > 1 && rect.height > 0.0 {
            let share = |index: usize| match growing {
                Some(tab) if tab.index == index && !tab.closing => tab.share,
                _ => 1.0,
            };
            let gap_before = |index: usize| match growing {
                Some(tab) if tab.index == index && tab.closing => tab.share,
                _ => 0.0,
            };
            let shares: f32 =
                (0..count).map(share).sum::<f32>() + (0..=count).map(gap_before).sum::<f32>();
            let least = TAB_MIN.min(strip.width);
            let full = ((strip.width + GAP) / shares - GAP).clamp(least, TAB_MAX);
            let mut x = strip.x;
            for index in 0..count {
                x += gap_before(index) * (full + GAP);
                let width = share(index) * (full + GAP);
                tabs.push(RectF::new(x, y, (width - GAP).max(0.0), BUTTON));
                x += width;
            }
            max_scroll = (x - GAP - strip.right()).max(0.0);
            for tab in &mut tabs {
                tab.x -= scroll.clamp(0.0, max_scroll);
            }
        }
        Self {
            rect,
            strip,
            tabs,
            max_scroll,
            new_tab,
            more,
        }
    }

    /// While the second tab opens, the title of the first one glides from where it stood alone.
    pub fn glide(&mut self, growing: Option<Growing>, text: &Text, model: &UiModel) {
        let Some(Growing {
            index: 1,
            share,
            closing: false,
        }) = growing
        else {
            return;
        };
        let [first, second] = self.tabs[..] else {
            return;
        };
        let title = self.lone_title(&model.tabs[0].title, text, model);
        let left = (title.x - TITLE_ROOM.0).max(self.strip.x);
        let right = (title.right() + TITLE_ROOM.1)
            .min(self.strip.right())
            .max(left);
        let x = left + (first.x - left) * share;
        let end = right + (first.right() - right) * share;
        self.tabs[0] = RectF::new(x, first.y, end - x, first.height);
        self.tabs[1].x = end + second.x - first.right();
    }

    fn lone_title(&self, title: &str, text: &Text, model: &UiModel) -> RectF {
        let width = text.width(title, Type::Strong);
        let center = (self.rect.width - width) / 2.0;
        let end = self.new_tab.x - 12.0;
        // Centered in the window, or as near to that as the buttons allow.
        let x = center.min(end - width).max(12.0);
        let overhang = model.window.overhang;
        RectF::new(x, overhang, width.min(end - x), self.rect.height - overhang)
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<Id> {
        if !self.rect.contains(x, y) {
            None
        } else if self.new_tab.contains(x, y) {
            Some(Id::NewTab)
        } else if self.more.contains(x, y) {
            Some(Id::More)
        } else {
            // The strip above and below a tab belongs to it, so the pointer can be thrown there.
            let in_strip = x >= self.strip.x && x < self.strip.right();
            let over = |tab: &RectF| x >= tab.x && x < tab.right();
            let index = self.tabs.iter().position(over).filter(|_| in_strip)?;
            if close_button(self.tabs[index]).contains(x, y) {
                Some(Id::CloseTab(index))
            } else {
                Some(Id::Tab(index))
            }
        }
    }

    /// The scroll that shows this tab completely, and a bit of its neighbors.
    pub fn reveal(&self, index: usize, scroll: f32) -> f32 {
        let Some(tab) = self.tabs.get(index) else {
            return 0.0;
        };
        let peek = ((self.strip.width - tab.width) / 2.0).clamp(0.0, PEEK);
        let start = tab.x - peek - self.strip.x;
        let end = tab.right() + peek - self.strip.right();
        (scroll + start.min(0.0) + end.max(0.0)).clamp(0.0, self.max_scroll)
    }

    /// Whether the title of a tab does not fit.
    pub fn cut_off(&self, index: usize, text: &Text, model: &UiModel) -> bool {
        self.tabs.get(index).is_some_and(|tab| {
            let title = &model.tabs[index];
            text.width(&title.title, title_type(title.attention))
                > title_rect(*tab, false, true).width
        })
    }

    pub fn paint(&self, canvas: &mut Canvas, model: &UiModel) -> Result<()> {
        if self.rect.height == 0.0 {
            return Ok(());
        }
        let colors = canvas.colors.clone();
        // Windows draws its buttons through the corner that stays empty.
        let corner = model.window.caption_buttons;
        let left = RectF {
            width: self.rect.width - corner.width,
            ..self.rect
        };
        canvas.fill(left, 0.0, colors.bar);
        let below = self.rect.height - corner.height;
        if below > 0.0 {
            let rest = RectF::new(left.right(), corner.height, corner.width, below);
            canvas.fill(rest, 0.0, colors.bar);
        }

        let ink = if model.window.active {
            colors.bar_text
        } else {
            colors.bar_quiet
        };
        let overhang = model.window.overhang;
        if let [only] = model.tabs {
            let rect = self.lone_title(&only.title, canvas.text, model);
            canvas.write(&only.title, Type::Strong, rect, Align::Left, ink)?;
        }
        canvas.clipped(self.strip, |canvas| {
            for (index, tab) in self.tabs.iter().enumerate() {
                if tab.right() > self.strip.x && tab.x < self.strip.right() {
                    paint_tab(canvas, model, index, *tab)?;
                }
            }
            Ok(())
        })?;
        if let (Some(first), Some(last)) = (self.tabs.first(), self.tabs.last()) {
            if first.x < self.strip.x {
                fade(canvas, (self.strip.x, overhang), 1.0);
            }
            if last.right() > self.strip.right() + 0.5 {
                fade(canvas, (self.strip.right(), overhang), -1.0);
            }
        }
        for (id, icon, rect) in [
            (Id::NewTab, Icon::Plus, self.new_tab),
            (Id::More, Icon::More, self.more),
        ] {
            canvas.icon_button(id, icon, rect, colors.bar_hover, ink)?;
        }
        Ok(())
    }
}

fn close_button(tab: RectF) -> RectF {
    tab.split_right(BUTTON).1
}

fn title_type(strong: bool) -> Type {
    if strong { Type::Strong } else { Type::Body }
}

fn title_rect(tab: RectF, dot: bool, closable: bool) -> RectF {
    let start = tab.x + if dot { 24.0 } else { TITLE_ROOM.0 };
    let end = tab.right() - if closable { BUTTON } else { TITLE_ROOM.1 };
    RectF::new(start, tab.y, (end - start).max(0.0), tab.height)
}

fn paint_tab(canvas: &mut Canvas, model: &UiModel, index: usize, tab: RectF) -> Result<()> {
    let colors = canvas.colors.clone();
    let info = &model.tabs[index];
    let active = index == model.active_tab;
    let hover = canvas
        .hovered(Id::Tab(index), 0)
        .max(canvas.hovered(Id::CloseTab(index), 0));
    if active {
        canvas.lift(tab, 8.0);
        canvas.fill(tab, 8.0, colors.tab);
        if colors.outlined {
            canvas.outline(tab, 8.0, colors.accent, 2.0);
        }
    } else if hover > 0.0 {
        canvas.fill(tab, 8.0, colors.bar.mix(colors.bar_hover, hover));
    }
    let attention = info.attention && !active;
    if attention {
        canvas.disc((tab.x + 14.0, tab.center().1), 3.0, colors.bar_accent);
    }
    let bright = (active || attention) && model.window.active;
    let ink = if bright {
        colors.bar_text
    } else {
        colors.bar_quiet
    };
    let title = title_rect(tab, attention, hover > 0.0);
    canvas.write(&info.title, title_type(attention), title, Align::Left, ink)?;
    if hover > 0.0 {
        let button = close_button(tab);
        let over = canvas.hovered(Id::CloseTab(index), 0);
        let under = if active { colors.tab } else { colors.bar_hover };
        canvas.faded(hover, |canvas| {
            let spot = button.inset(4.0, 4.0);
            canvas.fill(spot, 6.0, under.mix(colors.bar_text, 0.12 * over));
            canvas.icon(Icon::Close, button.center(), ink)
        })?;
    }
    Ok(())
}

/// Hides the hard edge where tabs scroll out of sight.
fn fade(canvas: &mut Canvas, (x, y): (f32, f32), direction: f32) {
    let bar = canvas.colors.bar;
    for step in 0..FADE as i32 {
        let x = x + direction * step as f32;
        let x = if direction < 0.0 { x - 1.0 } else { x };
        let alpha = 1.0 - (step as f32 + 0.5) / FADE;
        let _ = canvas.faded(alpha, |canvas| {
            canvas.fill(RectF::new(x, y, 1.0, HEIGHT), 0.0, bar);
            Ok(())
        });
    }
}
