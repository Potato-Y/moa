//! The settings on the Look and Terminal pages. Each has a control, and every control holds a
//! whole number, so the pointer and the keyboard change all of them the same way.

use super::{Page, UiModel, strings::Strings};
use crate::{
    model::CursorShape,
    settings::{
        Bell, FONT_SIZE, LINE_HEIGHT, OPACITY, PADDING, RightClick, SCROLLBACK_LINES, Settings,
    },
};
use std::ops::RangeInclusive;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Field {
    Font,
    FontSize,
    LineHeight,
    Padding,
    Opacity,
    Cursor,
    CursorBlink,
    Shell,
    StartFolder,
    Scrollback,
    Bell,
    CopyOnSelect,
    RightClick,
    ConfirmPaste,
    RestoreWindow,
    ConfirmClose,
    CheckUpdates,
}

/// `None` is a line between groups.
pub const LOOK: [Option<Field>; 8] = [
    Some(Field::Font),
    Some(Field::FontSize),
    Some(Field::LineHeight),
    Some(Field::Padding),
    Some(Field::Opacity),
    None,
    Some(Field::Cursor),
    Some(Field::CursorBlink),
];
pub const TERMINAL: [Option<Field>; 12] = [
    Some(Field::Shell),
    Some(Field::StartFolder),
    Some(Field::Scrollback),
    None,
    Some(Field::Bell),
    Some(Field::RightClick),
    Some(Field::CopyOnSelect),
    Some(Field::ConfirmPaste),
    None,
    Some(Field::RestoreWindow),
    Some(Field::ConfirmClose),
    Some(Field::CheckUpdates),
];

const CURSORS: [CursorShape; 4] = [
    CursorShape::Block,
    CursorShape::HollowBlock,
    CursorShape::Bar,
    CursorShape::Underline,
];
const BELLS: [Bell; 3] = [Bell::Off, Bell::Visual, Bell::Sound];
const RIGHT_CLICKS: [RightClick; 2] = [RightClick::Menu, RightClick::Paste];

const LINE_HEIGHT_STEPS: f32 = 20.0;
const OPACITY_STEPS: f32 = 20.0;
const SCROLLBACK_STEP: u32 = 1000;

pub enum Control {
    Switch(bool),
    Segments {
        options: Vec<&'static str>,
        chosen: usize,
    },
    Stepper(Number),
    Slider(Number),
    /// Goes to a list or a dialog.
    Opens(String),
    /// Goes to another program.
    Leaves(String),
}

/// Counted in steps. A value from the settings file can lie between two steps.
pub struct Number {
    pub steps: f32,
    pub range: RangeInclusive<i32>,
    pub text: String,
}

impl Number {
    fn new(value: f32, range: RangeInclusive<f32>, steps_per_unit: f32, text: String) -> Self {
        let step = |value: f32| (value * steps_per_unit).round() as i32;
        Self {
            steps: value * steps_per_unit,
            range: step(*range.start())..=step(*range.end()),
            text,
        }
    }
}

impl Control {
    /// The value `amount` steps away. `None` when there is nowhere to go.
    pub fn step(&self, amount: i32) -> Option<i32> {
        match self {
            Self::Switch(on) => ((amount > 0) != *on).then_some((amount > 0).into()),
            Self::Segments { options, chosen } => {
                let next = (*chosen as i32)
                    .saturating_add(amount)
                    .clamp(0, options.len() as i32 - 1);
                (next != *chosen as i32).then_some(next)
            }
            Self::Stepper(number) | Self::Slider(number) => {
                // A hair of tolerance, since 1.15 * 20 is not exactly 23.
                let from = if amount > 0 {
                    (number.steps + 0.001).floor()
                } else {
                    (number.steps - 0.001).ceil()
                };
                let next = (from as i32)
                    .saturating_add(amount)
                    .clamp(*number.range.start(), *number.range.end());
                (next as f32 != number.steps).then_some(next)
            }
            Self::Opens(_) | Self::Leaves(_) => None,
        }
    }
}

impl Field {
    pub fn label(self, strings: &Strings) -> &'static str {
        match self {
            Self::Font => strings.font,
            Self::FontSize => strings.font_size,
            Self::LineHeight => strings.line_height,
            Self::Padding => strings.padding,
            Self::Opacity => strings.opacity,
            Self::Cursor => strings.cursor,
            Self::CursorBlink => strings.cursor_blink,
            Self::Shell => strings.shell,
            Self::StartFolder => strings.start_folder,
            Self::Scrollback => strings.scrollback,
            Self::Bell => strings.bell,
            Self::CopyOnSelect => strings.copy_on_select,
            Self::RightClick => strings.right_click,
            Self::ConfirmPaste => strings.confirm_paste,
            Self::RestoreWindow => strings.restore_window,
            Self::ConfirmClose => strings.confirm_close,
            Self::CheckUpdates => strings.check_updates,
        }
    }

    pub fn control(self, model: &UiModel, strings: &Strings) -> Control {
        let settings = model.settings;
        let segments = |options: &[&'static str], chosen: Option<usize>| Control::Segments {
            options: options.into(),
            chosen: chosen.unwrap_or(0),
        };
        match self {
            Self::Font => Control::Opens(match settings.font_family.as_str() {
                "" => strings.default_font.into(),
                family => family.into(),
            }),
            Self::FontSize => {
                let size = settings.font_size;
                Control::Stepper(Number::new(size, FONT_SIZE, 1.0, size.to_string()))
            }
            Self::LineHeight => {
                let height = settings.line_height;
                let text = format!("{height:.2}");
                Control::Slider(Number::new(height, LINE_HEIGHT, LINE_HEIGHT_STEPS, text))
            }
            Self::Padding => Control::Slider(Number {
                steps: settings.padding as f32,
                range: *PADDING.start() as i32..=*PADDING.end() as i32,
                text: settings.padding.to_string(),
            }),
            Self::Opacity => {
                let text = format!("{:.0}%", settings.opacity * 100.0);
                Control::Slider(Number::new(settings.opacity, OPACITY, OPACITY_STEPS, text))
            }
            Self::Cursor => segments(
                &[
                    strings.cursor_block,
                    strings.cursor_hollow,
                    strings.cursor_bar,
                    strings.cursor_underline,
                ],
                CURSORS.iter().position(|shape| *shape == settings.cursor),
            ),
            Self::CursorBlink => Control::Switch(settings.cursor_blink),
            Self::Shell => Control::Opens(match &settings.shell {
                None => strings.default_shell.into(),
                Some(command) => model
                    .shells
                    .iter()
                    .find(|shell| shell.command == *command)
                    .map_or(command, |shell| &shell.label)
                    .clone(),
            }),
            Self::StartFolder => Control::Opens(match &settings.start_dir {
                None => strings.home_folder.into(),
                // The last part tells folders apart. A drive has no such part.
                Some(folder) => folder
                    .file_name()
                    .unwrap_or(folder.as_os_str())
                    .to_string_lossy()
                    .into(),
            }),
            Self::Scrollback => {
                let lines = settings.scrollback_lines;
                Control::Stepper(Number {
                    steps: lines as f32 / SCROLLBACK_STEP as f32,
                    range: (SCROLLBACK_LINES.start() / SCROLLBACK_STEP) as i32
                        ..=(SCROLLBACK_LINES.end() / SCROLLBACK_STEP) as i32,
                    text: grouped(lines),
                })
            }
            Self::Bell => segments(
                &[strings.bell_off, strings.bell_visual, strings.bell_sound],
                BELLS.iter().position(|bell| *bell == settings.bell),
            ),
            Self::CopyOnSelect => Control::Switch(settings.copy_on_select),
            Self::RightClick => segments(
                &[strings.right_click_menu, strings.right_click_paste],
                RIGHT_CLICKS
                    .iter()
                    .position(|click| *click == settings.right_click),
            ),
            Self::ConfirmPaste => Control::Switch(settings.confirm_multiline_paste),
            Self::RestoreWindow => Control::Switch(settings.restore_window),
            Self::ConfirmClose => Control::Switch(settings.confirm_close),
            Self::CheckUpdates => Control::Switch(settings.check_updates),
        }
    }

    /// `value` comes from the control, so it is in range.
    pub fn set(self, settings: &mut Settings, value: i32) {
        match self {
            Self::FontSize => settings.font_size = value as f32,
            Self::LineHeight => settings.line_height = value as f32 / LINE_HEIGHT_STEPS,
            Self::Padding => settings.padding = value as u32,
            Self::Opacity => settings.opacity = value as f32 / OPACITY_STEPS,
            Self::Cursor => settings.cursor = CURSORS[value as usize],
            Self::CursorBlink => settings.cursor_blink = value != 0,
            Self::Scrollback => settings.scrollback_lines = value as u32 * SCROLLBACK_STEP,
            Self::Bell => settings.bell = BELLS[value as usize],
            Self::CopyOnSelect => settings.copy_on_select = value != 0,
            Self::RightClick => settings.right_click = RIGHT_CLICKS[value as usize],
            Self::ConfirmPaste => settings.confirm_multiline_paste = value != 0,
            Self::RestoreWindow => settings.restore_window = value != 0,
            Self::ConfirmClose => settings.confirm_close = value != 0,
            Self::CheckUpdates => settings.check_updates = value != 0,
            // Set from a list or a dialog.
            Self::Font | Self::Shell | Self::StartFolder => {}
        }
    }
}

/// The settings, with everything on `page` as it is in `from`.
pub fn with_page(page: Page, settings: &Settings, from: &Settings) -> Settings {
    let mut new = settings.clone();
    match page {
        Page::Theme => new.theme.clone_from(&from.theme),
        Page::Look => copy(&LOOK, from, &mut new),
        Page::Terminal => copy(&TERMINAL, from, &mut new),
        Page::Shortcuts => new.keys = from.keys.clone(),
    }
    new
}

fn copy(fields: &[Option<Field>], from: &Settings, to: &mut Settings) {
    for field in fields.iter().flatten() {
        match field {
            Field::Font => to.font_family.clone_from(&from.font_family),
            Field::FontSize => to.font_size = from.font_size,
            Field::LineHeight => to.line_height = from.line_height,
            Field::Padding => to.padding = from.padding,
            Field::Opacity => to.opacity = from.opacity,
            Field::Cursor => to.cursor = from.cursor,
            Field::CursorBlink => to.cursor_blink = from.cursor_blink,
            Field::Shell => to.shell.clone_from(&from.shell),
            Field::StartFolder => to.start_dir.clone_from(&from.start_dir),
            Field::Scrollback => to.scrollback_lines = from.scrollback_lines,
            Field::Bell => to.bell = from.bell,
            Field::CopyOnSelect => to.copy_on_select = from.copy_on_select,
            Field::RightClick => to.right_click = from.right_click,
            Field::ConfirmPaste => to.confirm_multiline_paste = from.confirm_multiline_paste,
            Field::RestoreWindow => to.restore_window = from.restore_window,
            Field::ConfirmClose => to.confirm_close = from.confirm_close,
            Field::CheckUpdates => to.check_updates = from.check_updates,
        }
    }
}

fn grouped(number: u32) -> String {
    let digits = number.to_string();
    let mut text = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index) % 3 == 0 {
            text.push(',');
        }
        text.push(digit);
    }
    text
}
