//! The parts the panel is made of: where the pointer can hit them and how they look.

use super::{
    Id, RectF, UiModel,
    draw::{Align, Canvas, Icon, Text, Type},
    fields::{Control, Number},
};
use crate::model::Rgb;
use std::ops::Range;
use windows::core::Result;

pub const ROW: f32 = 44.0;
/// A label above a row of segments.
pub const TALL_ROW: f32 = 72.0;
pub const BUTTON: f32 = 32.0;
/// Rows reach this far out of the text column, so their highlight has room around the text.
pub const BLEED: f32 = 8.0;
/// Segments and the ends of a stepper sit inside their track.
const INSET: f32 = 2.0;
const INLINE_SEGMENTS: f32 = 172.0;
const STEPPER: f32 = 132.0;
const SLIDER_LABEL: f32 = 88.0;
const SLIDER_VALUE: f32 = 44.0;
const KNOB: f32 = 7.0;
const SWITCH: (f32, f32) = (40.0, 24.0);
const SWATCH: (f32, f32) = (68.0, 28.0);
/// The column of the check mark.
const CHECK: f32 = 24.0;
/// The row with the icon, the name, and the version of moa.
pub const ABOUT_ROW: f32 = 56.0;
const APP_ICON: f32 = 48.0;

/// Motion parts that are not under the pointer.
const SLIDE: u8 = 100;

pub struct Item {
    /// `None` for what is only looked at.
    pub id: Option<Id>,
    pub rect: RectF,
    pub kind: Kind,
}

pub enum Kind {
    Title(&'static str),
    /// Quiet, next to the title.
    Hint(&'static str),
    /// The typed name, in place of the title.
    Search {
        text: String,
        /// Keys go here now.
        typing: bool,
    },
    Icon(Icon),
    Segments {
        options: Vec<&'static str>,
        chosen: usize,
    },
    Field {
        label: &'static str,
        control: Control,
        /// Room taken by the button that clears the field.
        clearable: bool,
    },
    Theme {
        index: usize,
        chosen: bool,
        removable: bool,
    },
    /// In place of an empty list.
    Empty(&'static str),
    Choice {
        label: String,
        /// Shown in its own font.
        font: bool,
        chosen: bool,
    },
    Shortcut {
        label: &'static str,
        chord: String,
        recording: bool,
        note: String,
        parts: ShortcutParts,
    },
    Button {
        label: &'static str,
        enabled: bool,
    },
    Linked {
        text: String,
        link: Range<usize>,
    },
    /// The clickable part of a `Linked`.
    Link,
    Line,
    /// The icon and the name of moa over this version.
    About(String),
    /// Quiet, over several lines if it has to.
    Note(&'static str),
}

impl Item {
    /// Which part is under the pointer, for things that can be pressed.
    pub fn part_at(&self, x: f32, y: f32) -> Option<u8> {
        if !self.rect.contains(x, y) {
            return None;
        }
        let inner = self.rect.inset(BLEED, 0.0);
        let segments = |track: RectF, count: usize| {
            segments(track, count)
                .position(|segment| segment.contains(x, y))
                .map(|index| index as u8)
        };
        match &self.kind {
            Kind::Segments { options, .. } => segments(self.rect, options.len()),
            Kind::Field { control, .. } => match control {
                Control::Switch(_) | Control::Opens(_) | Control::Leaves(_) => Some(0),
                Control::Segments { options, .. } => {
                    segments(segments_track(inner, options.len()), options.len())
                }
                Control::Stepper(_) => stepper_ends(inner)
                    .iter()
                    .position(|end| end.contains(x, y))
                    .map(|index| index as u8),
                Control::Slider(_) => slider_track(inner)
                    .inset(-KNOB - 4.0, 0.0)
                    .contains(x, y)
                    .then_some(0),
            },
            Kind::Title(_)
            | Kind::Hint(_)
            | Kind::Search { .. }
            | Kind::Empty(_)
            | Kind::Linked { .. }
            | Kind::Line
            | Kind::About(_)
            | Kind::Note(_) => None,
            _ => Some(0),
        }
    }

    /// The value a press on `part` gives. A slider takes it from the pointer.
    pub fn value_at(&self, part: u8, x: f32) -> Option<i32> {
        let Kind::Field { control, .. } = &self.kind else {
            return None;
        };
        match control {
            Control::Switch(on) => control.step(if *on { -1 } else { 1 }),
            Control::Segments { .. } => Some(part.into()),
            Control::Stepper(_) => control.step(if part == 0 { -1 } else { 1 }),
            Control::Slider(number) => {
                let track = slider_track(self.rect.inset(BLEED, 0.0));
                let share = ((x - track.x) / track.width).clamp(0.0, 1.0);
                let (first, last) = (*number.range.start(), *number.range.end());
                Some(first + ((last - first) as f32 * share).round() as i32)
            }
            Control::Opens(_) | Control::Leaves(_) => None,
        }
    }

    /// `ring` is the color of the line around the item that has the focus.
    pub fn paint(&self, canvas: &mut Canvas, model: &UiModel, ring: Option<Rgb>) -> Result<()> {
        let inner = self.rect.inset(BLEED, 0.0);
        let colors = canvas.colors.clone();
        match (&self.kind, self.id) {
            (Kind::Title(text), _) => {
                canvas.write(text, Type::Title, self.rect, Align::Left, colors.text)?;
            }
            (Kind::Hint(text), _) => {
                canvas.write(text, Type::Small, self.rect, Align::Right, colors.quiet)?;
            }
            (Kind::Search { text, typing }, _) => {
                paint_search(canvas, self.rect, text, *typing)?;
            }
            (Kind::Empty(text), _) => {
                canvas.write(text, Type::Body, inner, Align::Left, colors.quiet)?;
            }
            (Kind::Icon(icon), Some(id)) => {
                canvas.icon_button(id, *icon, self.rect, colors.control_hover, colors.quiet)?;
            }
            (Kind::Segments { options, chosen }, Some(id)) => {
                paint_segments(canvas, id, self.rect, options, *chosen)?;
            }
            (
                Kind::Field {
                    label,
                    control,
                    clearable,
                },
                Some(id),
            ) => {
                paint_field(canvas, id, inner, label, control, *clearable)?;
            }
            (
                Kind::Theme {
                    index,
                    chosen,
                    removable,
                },
                Some(id),
            ) => {
                self.paint_row(canvas, id);
                paint_theme(canvas, model, inner, *index, *chosen, *removable)?;
            }
            (
                Kind::Choice {
                    label,
                    font,
                    chosen,
                },
                Some(id),
            ) => {
                self.paint_row(canvas, id);
                let (text, mark) = inner.split_right(CHECK);
                if *font {
                    canvas.write_in(label, label, text, colors.text)?;
                } else {
                    canvas.write(label, Type::Body, text, Align::Left, colors.text)?;
                }
                if *chosen {
                    canvas.icon(Icon::Check, mark.center(), colors.link)?;
                }
            }
            (
                Kind::Shortcut {
                    label,
                    chord,
                    recording,
                    note,
                    parts,
                },
                Some(id),
            ) => {
                self.paint_row(canvas, id);
                canvas.write_wrapped(label, Type::Body, parts.label, colors.text)?;
                canvas.write_wrapped(note, Type::Small, parts.note, colors.quiet)?;
                let fill = if *recording {
                    colors.accent
                } else {
                    colors.control
                };
                canvas.fill(parts.chip, 6.0, fill);
                if colors.outlined {
                    canvas.outline(parts.chip, 6.0, colors.hairline, 1.0);
                }
                let ink = if *recording {
                    colors.on_accent
                } else {
                    colors.text
                };
                canvas.write(chord, Type::Small, parts.chip, Align::Center, ink)?;
            }
            (Kind::Button { label, enabled }, Some(id)) => {
                let (hover, alpha) = if *enabled {
                    (canvas.hovered(id, 0), 1.0)
                } else {
                    (0.0, 0.5)
                };
                let fill = colors.control.mix(colors.control_hover, hover);
                canvas.faded(alpha, |canvas| {
                    canvas.fill(self.rect, 8.0, fill);
                    if colors.outlined {
                        canvas.outline(self.rect, 8.0, colors.hairline, 1.0);
                    }
                    canvas.write(label, Type::Body, self.rect, Align::Center, colors.text)
                })?;
            }
            (Kind::Linked { text, link }, _) => {
                canvas.write_linked(text, link.clone(), Type::Small, self.rect, colors.quiet)?;
            }
            (Kind::Line, _) => {
                canvas.hairline(self.rect.x, self.rect.center().1, self.rect.width);
            }
            (Kind::About(version), _) => {
                let icon = RectF {
                    width: APP_ICON,
                    ..inner.middle(APP_ICON)
                };
                canvas.app_icon(icon)?;
                let (_, text) = inner.split_right(inner.width - icon.width - 12.0);
                let (name, line) = (Type::Large.line(), Type::Body.line());
                let text = text.middle(name + line);
                let name = RectF {
                    height: name,
                    ..text
                };
                canvas.write("moa", Type::Large, name, Align::Left, colors.text)?;
                let line = RectF::new(text.x, name.bottom(), text.width, line);
                canvas.write(version, Type::Body, line, Align::Left, colors.quiet)?;
            }
            (Kind::Note(text), _) => {
                canvas.write_wrapped(text, Type::Small, self.rect, colors.quiet)?;
            }
            _ => {}
        }
        // An empty list has nothing to mark. The caret in the search shows where keys go.
        if let Some(ring) = ring
            && !matches!(self.kind, Kind::Empty(_))
        {
            // Rows are clipped at their edge, so the ring stays inside.
            let (rect, radius) = match self.kind {
                Kind::Segments { .. } | Kind::Button { .. } => (self.rect.inset(-3.0, -3.0), 11.0),
                _ => (self.rect, 8.0),
            };
            canvas.outline(rect, radius, ring, 2.0);
        }
        Ok(())
    }

    fn paint_row(&self, canvas: &mut Canvas, id: Id) {
        let hover = canvas.hovered(id, 0);
        let fill = canvas
            .colors
            .surface
            .mix(canvas.colors.control_hover, hover);
        if hover > 0.0 {
            canvas.fill(self.rect, 8.0, fill);
        }
    }
}

fn paint_search(canvas: &mut Canvas, field: RectF, text: &str, typing: bool) -> Result<()> {
    let colors = canvas.colors.clone();
    canvas.fill(field, 8.0, colors.control);
    if colors.outlined {
        canvas.outline(field, 8.0, colors.hairline, 1.0);
    }
    let (room, _) = field.inset(BLEED, 0.0).split_right(28.0);
    canvas.clipped(room, |canvas| {
        // The end of a long text stays in view.
        let width = canvas.text.width(text, Type::Body);
        let end = room.x + width.min(room.width - 3.0);
        let line = RectF::new(end - width, room.y, width, room.height);
        canvas.write(text, Type::Body, line, Align::Left, colors.text)?;
        if typing {
            let caret = RectF::new(end + 1.0, room.y, 1.5, room.height).middle(16.0);
            canvas.fill(caret, 0.0, colors.accent);
        }
        Ok(())
    })
}

fn paint_segments(
    canvas: &mut Canvas,
    id: Id,
    track: RectF,
    options: &[&str],
    chosen: usize,
) -> Result<()> {
    let colors = canvas.colors.clone();
    canvas.fill(track, 8.0, colors.control);
    if colors.outlined {
        canvas.outline(track, 8.0, colors.hairline, 1.0);
    }
    let all: Vec<RectF> = segments(track, options.len()).collect();
    let x = canvas
        .motion
        .value((id, SLIDE), chosen as f32, chosen as f32, 140);
    let knob = RectF {
        x: all[0].x + x * all[0].width,
        ..all[0]
    };
    if colors.outlined {
        canvas.fill(knob, 6.0, colors.accent);
    } else {
        canvas.lift(knob, 6.0);
        canvas.fill(knob, 6.0, colors.raised);
    }
    for (index, (option, segment)) in options.iter().zip(all).enumerate() {
        let hover = canvas.hovered(id, index as u8);
        let (ty, ink) = if index == chosen {
            let ink = if colors.outlined {
                colors.on_accent
            } else {
                colors.text
            };
            (Type::Strong, ink)
        } else {
            (Type::Body, colors.quiet.mix(colors.text, hover))
        };
        canvas.write(option, ty, segment.inset(4.0, 0.0), Align::Center, ink)?;
    }
    Ok(())
}

fn paint_field(
    canvas: &mut Canvas,
    id: Id,
    inner: RectF,
    label: &str,
    control: &Control,
    clearable: bool,
) -> Result<()> {
    let colors = canvas.colors.clone();
    let write_label = |canvas: &mut Canvas, width: f32| {
        let height = canvas.text.height(label, Type::Body, width);
        let y = inner.y + (inner.height - height) / 2.0;
        let rect = RectF::new(inner.x, y, width, height);
        canvas.write_wrapped(label, Type::Body, rect, colors.text)
    };
    match control {
        Control::Switch(on) => {
            let (width, height) = SWITCH;
            write_label(canvas, inner.width - width - 12.0)?;
            let y = inner.center().1 - height / 2.0;
            let track = RectF::new(inner.right() - width, y, width, height);
            let target = f32::from(*on);
            let at = canvas.motion.value((id, SLIDE), target, target, 140);
            let hover = canvas.hovered(id, 0);
            let off = colors.control_hover.mix(colors.raised, hover);
            canvas.fill(track, height / 2.0, off.mix(colors.accent, at));
            if colors.outlined || at < 1.0 {
                let edge = colors.control_hover.mix(colors.quiet, 0.6);
                let edge = edge.mix(colors.accent, at);
                canvas.outline(track, height / 2.0, edge, 1.0);
            }
            let x = track.x + height / 2.0 + at * (width - height);
            let knob = colors.quiet.mix(colors.on_accent, at);
            canvas.disc((x, track.center().1), height / 2.0 - 5.0, knob);
        }
        Control::Segments { options, chosen } => {
            let track = segments_track(inner, options.len());
            if stacked(options.len()) {
                let rect = RectF::new(inner.x, inner.y + 8.0, inner.width, 18.0);
                canvas.write(label, Type::Body, rect, Align::Left, colors.text)?;
            } else {
                write_label(canvas, inner.width - track.width - 12.0)?;
            }
            paint_segments(canvas, id, track, options, *chosen)?;
        }
        Control::Stepper(number) => {
            let track = stepper_track(inner);
            write_label(canvas, inner.width - track.width - 12.0)?;
            canvas.fill(track, 8.0, colors.control);
            if colors.outlined {
                canvas.outline(track, 8.0, colors.hairline, 1.0);
            }
            let ends = stepper_ends(inner)
                .into_iter()
                .zip([Icon::Minus, Icon::Plus]);
            for (part, (rect, icon)) in ends.enumerate() {
                let possible = control.step(if part == 0 { -1 } else { 1 }).is_some();
                let hover = canvas.hovered(id, part as u8);
                if possible && hover > 0.0 {
                    canvas.fill(rect, 6.0, colors.control.mix(colors.raised, hover));
                }
                let ink = if possible {
                    colors.text
                } else {
                    colors.control.mix(colors.text, 0.3)
                };
                canvas.icon(icon, rect.center(), ink)?;
            }
            canvas.write(&number.text, Type::Body, track, Align::Center, colors.text)?;
        }
        Control::Slider(number) => {
            let track = slider_track(inner);
            write_label(canvas, SLIDER_LABEL - 8.0)?;
            let y = track.center().1;
            let line = RectF::new(track.x, y - 2.0, track.width, 4.0);
            canvas.fill(line, 2.0, colors.raised.mix(colors.quiet, 0.25));
            let knob = track.x + track.width * share(number);
            let filled = RectF {
                width: knob - track.x,
                ..line
            };
            canvas.fill(filled, 2.0, colors.accent);
            let hover = canvas.hovered(id, 0);
            canvas.disc((knob, y), KNOB + 2.0, colors.surface);
            canvas.disc((knob, y), KNOB + hover, colors.accent);
            let (_, value) = inner.split_right(SLIDER_VALUE);
            canvas.write(&number.text, Type::Body, value, Align::Right, colors.quiet)?;
        }
        Control::Opens(value) | Control::Leaves(value) => {
            let label_width = canvas.text.width(label, Type::Body);
            canvas.write(label, Type::Body, inner, Align::Left, colors.text)?;
            let hover = canvas.hovered(id, 0);
            let mut end = inner.right();
            if clearable {
                end -= 32.0;
            }
            let icon = match control {
                Control::Leaves(_) => Icon::Leave,
                _ => Icon::Forward,
            };
            canvas.icon(
                icon,
                (end - 5.0, inner.center().1),
                colors.quiet.mix(colors.text, hover),
            )?;
            let x = inner.x + label_width + 16.0;
            let rect = RectF::new(x, inner.y, end - 18.0 - x, inner.height);
            let ink = colors.quiet.mix(colors.text, hover);
            canvas.write(value, Type::Body, rect, Align::Right, ink)?;
        }
    }
    Ok(())
}

fn paint_theme(
    canvas: &mut Canvas,
    model: &UiModel,
    inner: RectF,
    index: usize,
    chosen: bool,
    removable: bool,
) -> Result<()> {
    let theme = &model.themes[index].theme;
    let colors = canvas.colors.clone();
    let (width, height) = SWATCH;
    let swatch = RectF::new(inner.x, inner.center().1 - height / 2.0, width, height);
    canvas.fill(swatch, 6.0, theme.background);
    let edge: Rgb = colors.surface.mix(colors.text, 0.25);
    canvas.outline(swatch, 6.0, edge, 1.0);
    for (dot, color) in theme.palette[1..=6].iter().enumerate() {
        let x = swatch.x + 9.0 + dot as f32 * 10.0;
        canvas.disc((x, swatch.center().1), 3.25, *color);
    }
    let (mut name, mark) = inner.split_right(if chosen { CHECK } else { 0.0 });
    if chosen {
        canvas.icon(Icon::Check, mark.center(), colors.link)?;
    }
    if removable {
        name.width = remove_button(inner, chosen).x - 4.0 - name.x;
    }
    let taken = swatch.width + 12.0;
    name.x += taken;
    name.width -= taken;
    let ty = if chosen { Type::Strong } else { Type::Body };
    canvas.write(&theme.name, ty, name, Align::Left, colors.text)
}

/// At the end of a theme, left of the check mark if there is one.
pub fn remove_button(inner: RectF, chosen: bool) -> RectF {
    let (rest, _) = inner.split_right(if chosen { CHECK } else { 0.0 });
    rest.split_right(28.0).1.middle(28.0)
}

/// One segment after another inside the track.
fn segments(track: RectF, count: usize) -> impl Iterator<Item = RectF> {
    let track = track.inset(INSET, INSET);
    let width = track.width / count as f32;
    (0..count).map(move |index| RectF {
        x: track.x + index as f32 * width,
        width,
        ..track
    })
}

/// More than three options need the whole width.
pub fn stacked(options: usize) -> bool {
    options > 3
}

fn segments_track(inner: RectF, options: usize) -> RectF {
    if stacked(options) {
        return RectF::new(inner.x, inner.y + 32.0, inner.width, BUTTON);
    }
    let (_, track) = inner.split_right(INLINE_SEGMENTS);
    track.middle(BUTTON)
}

fn stepper_track(inner: RectF) -> RectF {
    let (_, track) = inner.split_right(STEPPER);
    track.middle(BUTTON)
}

fn stepper_ends(inner: RectF) -> [RectF; 2] {
    let track = stepper_track(inner).inset(INSET, INSET);
    [track.x, track.right() - track.height].map(|x| RectF {
        x,
        width: track.height,
        ..track
    })
}

/// As tall as the row, so it is easy to hit.
fn slider_track(inner: RectF) -> RectF {
    let start = inner.x + SLIDER_LABEL + KNOB;
    let end = inner.right() - SLIDER_VALUE - KNOB;
    RectF::new(start, inner.y, end - start, inner.height)
}

fn share(number: &Number) -> f32 {
    let (first, last) = (*number.range.start() as f32, *number.range.end() as f32);
    ((number.steps - first) / (last - first)).clamp(0.0, 1.0)
}

/// Where things are in a shortcut row, whose height depends on its texts.
#[derive(Clone, Copy)]
pub struct ShortcutParts {
    pub height: f32,
    label: RectF,
    note: RectF,
    chip: RectF,
}

impl ShortcutParts {
    /// `inner` is the row without its bleed. Its height does not matter.
    pub fn new(
        text: &Text,
        inner: RectF,
        label: &str,
        chord: &str,
        note: &str,
        resettable: bool,
    ) -> Self {
        let chip_width = (text.width(chord, Type::Small) + 16.0).max(48.0);
        let reset = if resettable { 32.0 } else { 0.0 };
        let label_width = inner.width - chip_width - 8.0 - reset;
        let label_height = text.height(label, Type::Body, label_width);
        let note_height = match note {
            "" => 0.0,
            note => text.height(note, Type::Small, inner.width),
        };
        let around = if note.is_empty() { 8.0 } else { 16.0 };
        let height = (label_height + note_height + around).max(ROW);
        let y = inner.y + (height - label_height - note_height) / 2.0;
        let label = RectF::new(inner.x, y, label_width, label_height);
        let line = RectF::new(inner.x, y, inner.width, label_height);
        let (_, chip) = line.split_right(chip_width);
        Self {
            height,
            label,
            note: RectF::new(inner.x, label.bottom(), inner.width, note_height),
            chip: chip.middle(24.0),
        }
    }

    /// The button left of the chord.
    pub fn reset(&self) -> RectF {
        let center = self.chip.center().1;
        RectF::new(self.chip.x - 32.0, center - 14.0, 28.0, 28.0)
    }
}
