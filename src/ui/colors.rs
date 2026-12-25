use super::UiModel;
use crate::model::Rgb;
use windows::Win32::Graphics::Gdi::{
    COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT, COLOR_HOTLIGHT, COLOR_WINDOW, COLOR_WINDOWTEXT,
    GetSysColor, SYS_COLOR_INDEX,
};

const WHITE: Rgb = Rgb::hex(0xffffff);
const BLACK: Rgb = Rgb::hex(0);
pub const READABLE: f64 = 4.5;

/// Every color of the interface. The comments say what each one is seen on.
#[derive(Clone, Debug, PartialEq)]
pub struct Colors {
    /// The title bar.
    pub bar: Rgb,
    pub bar_hover: Rgb,
    /// The active tab.
    pub tab: Rgb,
    /// On all three above.
    pub bar_text: Rgb,
    pub bar_quiet: Rgb,
    pub bar_accent: Rgb,

    /// Panel, banner, and tooltip.
    pub surface: Rgb,
    /// Buttons and tracks on a surface.
    pub control: Rgb,
    pub control_hover: Rgb,
    /// The chosen part of a control, and the knob of a switch.
    pub raised: Rgb,
    /// On all four above.
    pub text: Rgb,
    pub quiet: Rgb,
    pub link: Rgb,
    /// Filled parts and the focus ring.
    pub accent: Rgb,
    /// On the accent.
    pub on_accent: Rgb,
    pub hairline: Rgb,

    pub thumb: Rgb,
    pub shadow: f32,
    /// Controls need an outline, since their fill is the same as the surface.
    pub outlined: bool,
}

impl Colors {
    pub fn new(model: &UiModel) -> Self {
        if model.high_contrast {
            return Self::system();
        }
        let theme = model.theme;
        let dark = theme.background.is_dark();
        let (far, near) = if dark { (WHITE, BLACK) } else { (BLACK, WHITE) };
        // A background in the middle grays leaves no room for text plus a hover fill, so it moves
        // away from the text until there is.
        let base = away(theme.background, far, near, 7.0);
        let ink = readable(theme.foreground, &[base], 7.0);

        let bar = away(base.mix(ink, 0.05), far, near, 6.5);
        let bar_hover = away(bar.mix(ink, 0.07), far, near, 5.5);
        let tab = if dark {
            away(bar.mix(ink, 0.12), far, near, 5.5)
        } else {
            bar.mix(WHITE, 0.75)
        };
        let on_bar = [bar, bar_hover, tab];

        let surface = if dark {
            away(base.mix(WHITE, 0.05), far, near, 7.0)
        } else {
            base.mix(WHITE, 0.75)
        };
        let control = away(surface.mix(ink, 0.07), far, near, 6.0);
        let control_hover = away(surface.mix(ink, 0.13), far, near, 5.5);
        let raised = if dark {
            away(surface.mix(ink, 0.22), far, near, 5.0)
        } else {
            WHITE
        };
        let on_surface = [surface, control, control_hover, raised];

        let quiet = |on: &[Rgb], base: Rgb| readable(ink.mix(base, 0.35), on, READABLE);
        let accent = readable(theme.palette[4], &[surface, control], 3.0);
        Self {
            bar,
            bar_hover,
            tab,
            bar_text: readable(ink, &on_bar, READABLE),
            bar_quiet: quiet(&on_bar, bar),
            bar_accent: readable(theme.palette[4], &on_bar, 3.0),
            surface,
            control,
            control_hover,
            raised,
            text: readable(ink, &on_surface, READABLE),
            quiet: quiet(&on_surface, surface),
            link: readable(theme.palette[4], &on_surface, READABLE),
            accent,
            on_accent: readable(surface, &[accent], READABLE),
            hairline: surface.mix(ink, 0.12),
            thumb: ink.mix(base, 0.55),
            shadow: if dark { 0.34 } else { 0.13 },
            outlined: false,
        }
    }

    fn system() -> Self {
        let [window, text, highlight, on_highlight, link] = [
            COLOR_WINDOW,
            COLOR_WINDOWTEXT,
            COLOR_HIGHLIGHT,
            COLOR_HIGHLIGHTTEXT,
            COLOR_HOTLIGHT,
        ]
        .map(system_color);
        let hover = window.mix(text, 0.15);
        Self {
            bar: window,
            bar_hover: hover,
            tab: window,
            bar_text: text,
            bar_quiet: text,
            bar_accent: link,
            surface: window,
            control: window,
            control_hover: hover,
            raised: window,
            text,
            quiet: text,
            link,
            accent: highlight,
            on_accent: on_highlight,
            hairline: text,
            thumb: text,
            shadow: 0.0,
            outlined: true,
        }
    }
}

fn system_color(index: SYS_COLOR_INDEX) -> Rgb {
    let [r, g, b, _] = unsafe { GetSysColor(index) }.to_le_bytes();
    Rgb::new(r, g, b)
}

/// Moves `color` toward `near` until `far` stands out against it by `contrast`.
fn away(color: Rgb, far: Rgb, near: Rgb, contrast: f64) -> Rgb {
    first(color, near, |color| far.contrast(color) >= contrast)
}

/// The color closest to `color` that reads on all of `surfaces`.
fn readable(color: Rgb, surfaces: &[Rgb], contrast: f64) -> Rgb {
    let worst = |color: Rgb| {
        surfaces
            .iter()
            .map(|surface| surface.contrast(color))
            .fold(f64::MAX, f64::min)
    };
    let end = if worst(WHITE) > worst(BLACK) {
        WHITE
    } else {
        BLACK
    };
    first(color, end, |color| worst(color) >= contrast)
}

fn first(from: Rgb, to: Rgb, good: impl Fn(Rgb) -> bool) -> Rgb {
    (0..=50)
        .map(|step| from.mix(to, step as f32 / 50.0))
        .find(|color| good(*color))
        .unwrap_or(to)
}
