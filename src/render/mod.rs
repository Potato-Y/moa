//! Draws a [`Frame`](crate::model::Frame) with Direct2D and DirectWrite.

mod boxdraw;
mod gfx;
mod grid;
#[cfg(test)]
mod tests;
mod text;

pub use gfx::Gfx;
pub use grid::{GridPainter, PaintOptions};
pub use text::{CellMetrics, FontSettings, monospace_families};

use crate::model::Rgb;
use windows::Win32::Graphics::Direct2D::Common::{D2D_RECT_F, D2D1_COLOR_F};

fn rect(x: f32, y: f32, width: f32, height: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left: x,
        top: y,
        right: x + width,
        bottom: y + height,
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
