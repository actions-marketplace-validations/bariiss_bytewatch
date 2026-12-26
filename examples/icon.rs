//! Renders the app icon to a PNG file.
//!
//! Usage: cargo run --example icon -- out.png [SIZE]

use bytewatch::gfx::{Canvas, Color, Font, Rect, png};

fn main() {
    let mut args = std::env::args().skip(1);
    let path = args.next().unwrap_or_else(|| "icon.png".into());
    let size: usize = args.next().map_or(1024, |s| s.parse().expect("size must be a number"));

    // The canvas has no alpha channel. Drawing on black and on white shows how
    // much of the background shines through each pixel.
    let on_black = draw(size, 0x000000);
    let on_white = draw(size, 0xffffff);
    let mut rgba = Vec::with_capacity(size * size * 4);
    for (black, white) in on_black.iter().zip(&on_white) {
        let alpha = 255 - ((white & 0xff) - (black & 0xff));
        for shift in [16, 8, 0] {
            let value = (black >> shift & 0xff) * 255 / alpha.max(1);
            rgba.push(value.min(255) as u8);
        }
        rgba.push(alpha as u8);
    }
    std::fs::write(&path, png::encode(size as u32, size as u32, &rgba)).expect("could not write");
}

/// Two arrows on a rounded tile, on a 1024-point grid.
fn draw(size: usize, background: Color) -> Vec<u32> {
    let mut canvas = Canvas::new(Font::system().expect("no usable TrueType font found"));
    canvas.begin(size, size, size as f32 / 1024.0, background);
    canvas.rounded_rect(Rect::new(100.0, 100.0, 824.0, 824.0), 186.0, 0x1b1f27, 1.0);
    let mut arrow = |x: f32, tail: f32, tip: f32, color: Color| {
        let wing = if tip > tail { tip - 120.0 } else { tip + 120.0 };
        canvas.polyline(&[(x, tail), (x, tip)], 72.0, color);
        canvas.polyline(&[(x - 120.0, wing), (x, tip), (x + 120.0, wing)], 72.0, color);
    };
    arrow(364.0, 300.0, 724.0, 0x338ced);
    arrow(660.0, 724.0, 300.0, 0xe76624);
    canvas.pixels
}
