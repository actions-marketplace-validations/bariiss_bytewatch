//! A small software renderer: anti-aliased shapes and TrueType text.

mod canvas;
mod font;
pub mod png;
mod raster;

pub use canvas::{Align, Canvas, Color, Rect};
pub use font::Font;
