use super::font::Font;
use super::raster::{self, Coverage, Point};
use std::collections::HashMap;
use std::f32::consts::TAU;

/// 0xRRGGBB
pub type Color = u32;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn right(self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(self) -> f32 {
        self.y + self.h
    }

    pub fn contains(self, (x, y): Point) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

/// Glyph id, pixel size (bits) and horizontal sub-pixel step.
type GlyphKey = (u16, u32, u8);

/// Draws in logical points; `scale` maps them to physical pixels.
#[derive(Debug)]
pub struct Canvas {
    pub width: usize,
    pub height: usize,
    /// Rows from top to bottom, one 0x00RRGGBB value per pixel.
    pub pixels: Vec<u32>,
    scale: f32,
    clip: Rect,
    font: Font,
    glyphs: HashMap<GlyphKey, Coverage>,
}

impl Canvas {
    pub fn new(font: Font) -> Self {
        Self {
            width: 0,
            height: 0,
            pixels: Vec::new(),
            scale: 1.0,
            clip: Rect::default(),
            font,
            glyphs: HashMap::new(),
        }
    }

    /// Starts a frame of the given physical size.
    pub fn begin(&mut self, width: usize, height: usize, scale: f32, background: Color) {
        if self.scale != scale {
            self.glyphs.clear();
        }
        (self.width, self.height, self.scale) = (width, height, scale);
        self.pixels.clear();
        self.pixels.resize(width * height, background);
        self.clip_none();
    }

    /// Limits drawing to `area` until `clip_none` is called.
    pub fn clip(&mut self, area: Rect) {
        self.clip = self.snap(area);
    }

    pub fn clip_none(&mut self) {
        self.clip = Rect::new(0.0, 0.0, self.width as f32, self.height as f32);
    }

    /// Fills a rectangle whose edges are aligned to whole pixels.
    pub fn rect(&mut self, area: Rect, color: Color, alpha: f32) {
        let r = self.snap(area);
        let (x0, x1) = (r.x.max(self.clip.x), r.right().min(self.clip.right()));
        let (y0, y1) = (r.y.max(self.clip.y), r.bottom().min(self.clip.bottom()));
        if x0 >= x1 {
            return;
        }
        for y in y0 as usize..y1.max(0.0) as usize {
            let row = y * self.width;
            for pixel in &mut self.pixels[row + x0 as usize..row + x1 as usize] {
                *pixel = blend(*pixel, color, alpha);
            }
        }
    }

    pub fn rounded_rect(&mut self, area: Rect, radius: f32, color: Color, alpha: f32) {
        let r = radius.min(area.w / 2.0).min(area.h / 2.0).max(0.0);
        let corners = [
            (area.right() - r, area.y + r, 0.75),
            (area.right() - r, area.bottom() - r, 0.0),
            (area.x + r, area.bottom() - r, 0.25),
            (area.x + r, area.y + r, 0.5),
        ];
        let outline = corners
            .iter()
            .flat_map(|&(cx, cy, turn)| {
                (0..=8u8).map(move |i| {
                    let angle = (turn + f32::from(i) / 32.0) * TAU;
                    (cx + r * angle.cos(), cy + r * angle.sin())
                })
            })
            .collect();
        self.polygon(outline, color, alpha);
    }

    pub fn circle(&mut self, center: Point, radius: f32, color: Color) {
        self.polygon(circle(center, radius), color, 1.0);
    }

    pub fn polygon(&mut self, outline: Vec<Point>, color: Color, alpha: f32) {
        self.shape(vec![outline], color, alpha);
    }

    /// Strokes a line through `points` with round joins and caps.
    pub fn polyline(&mut self, points: &[Point], width: f32, color: Color) {
        let half = width / 2.0;
        let mut parts: Vec<Vec<Point>> = points.iter().map(|&p| circle(p, half)).collect();
        for pair in points.windows(2) {
            let ((ax, ay), (bx, by)) = (pair[0], pair[1]);
            let length = (bx - ax).hypot(by - ay);
            if length > 0.0 {
                let (nx, ny) = ((ay - by) / length * half, (bx - ax) / length * half);
                // Same winding as `circle`, so overlaps merge.
                parts.push(vec![
                    (ax - nx, ay - ny),
                    (bx - nx, by - ny),
                    (bx + nx, by + ny),
                    (ax + nx, ay + ny),
                ]);
            }
        }
        self.shape(parts, color, 1.0);
    }

    fn shape(&mut self, mut outlines: Vec<Vec<Point>>, color: Color, alpha: f32) {
        for point in outlines.iter_mut().flatten() {
            *point = (point.0 * self.scale, point.1 * self.scale);
        }
        let coverage = raster::fill(&outlines);
        composite(&mut self.pixels, self.width, self.clip, &coverage, (0, 0), color, alpha);
    }

    pub fn text_width(&self, text: &str, size: f32) -> f32 {
        text.chars().map(|c| self.font.advance(c).0).sum::<f32>() * size
    }

    /// Draws one line of text, vertically centred on `y` by its capital letters.
    pub fn text(&mut self, text: &str, (x, y): Point, size: f32, color: Color, align: Align) {
        let offset = match align {
            Align::Left => 0.0,
            Align::Center => self.text_width(text, size) / 2.0,
            Align::Right => self.text_width(text, size),
        };
        let pixel_size = size * self.scale;
        let baseline = (y * self.scale + self.font.cap_height * pixel_size / 2.0).round() as i32;
        let mut pen = (x - offset) * self.scale;
        for c in text.chars() {
            let (advance, inset) = self.font.advance(c);
            let at = pen + inset * pixel_size;
            let step = ((at - at.floor()) * 4.0) as u8;
            let glyph = self.font.glyph(c);
            let coverage = self.glyphs.entry((glyph, pixel_size.to_bits(), step)).or_insert_with(|| {
                let mut outlines = self.font.outlines(glyph);
                for point in outlines.iter_mut().flatten() {
                    *point = (point.0 * pixel_size + f32::from(step) / 4.0, point.1 * pixel_size);
                }
                raster::fill(&outlines)
            });
            let origin = (at.floor() as i32, baseline);
            composite(&mut self.pixels, self.width, self.clip, coverage, origin, color, 1.0);
            pen += advance * pixel_size;
        }
    }

    /// Shortens `text` with an ellipsis until it fits.
    pub fn elide(&self, text: &str, size: f32, max_width: f32) -> String {
        if self.text_width(text, size) <= max_width {
            return text.to_owned();
        }
        let mut kept: Vec<char> = text.chars().collect();
        while kept.pop().is_some() {
            let candidate = kept.iter().collect::<String>().trim_end().to_owned() + "…";
            if self.text_width(&candidate, size) <= max_width {
                return candidate;
            }
        }
        String::new()
    }

    fn snap(&self, r: Rect) -> Rect {
        let limit = |v: f32, max: usize| (v * self.scale).round().clamp(0.0, max as f32);
        let (x0, x1) = (limit(r.x, self.width), limit(r.right(), self.width));
        let (y0, y1) = (limit(r.y, self.height), limit(r.bottom(), self.height));
        // Hairlines must stay visible at every scale.
        let x1 = if r.w > 0.0 && x1 == x0 { (x0 + 1.0).min(self.width as f32) } else { x1 };
        let y1 = if r.h > 0.0 && y1 == y0 { (y0 + 1.0).min(self.height as f32) } else { y1 };
        Rect::new(x0, y0, x1 - x0, y1 - y0)
    }
}

fn circle((cx, cy): Point, radius: f32) -> Vec<Point> {
    let steps = if radius > 3.0 { 32 } else { 12 };
    (0..steps)
        .map(|i| {
            let angle = i as f32 / steps as f32 * TAU;
            (cx + radius * angle.cos(), cy + radius * angle.sin())
        })
        .collect()
}

fn composite(
    pixels: &mut [u32],
    stride: usize,
    clip: Rect,
    coverage: &Coverage,
    (dx, dy): (i32, i32),
    color: Color,
    alpha: f32,
) {
    if coverage.width == 0 {
        return;
    }
    let (left, right) = (clip.x as i32, clip.right() as i32);
    let (top, bottom) = (clip.y as i32, clip.bottom() as i32);
    for (row, values) in coverage.values.chunks_exact(coverage.width).enumerate() {
        let y = coverage.top + dy + row as i32;
        if y < top || y >= bottom {
            continue;
        }
        for (column, &value) in values.iter().enumerate() {
            let x = coverage.left + dx + column as i32;
            if value > 0.002 && x >= left && x < right {
                let pixel = &mut pixels[y as usize * stride + x as usize];
                *pixel = blend(*pixel, color, value * alpha);
            }
        }
    }
}

fn blend(under: u32, over: u32, alpha: f32) -> u32 {
    let a = (alpha.clamp(0.0, 1.0) * 256.0 + 0.5) as u32;
    let mix = |shift: u32| {
        let (u, o) = (under >> shift & 0xff, over >> shift & 0xff);
        ((u * (256 - a) + o * a) >> 8) << shift
    };
    mix(16) | mix(8) | mix(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn canvas(scale: f32) -> Canvas {
        let mut c = Canvas::new(Font::system().expect("a system font"));
        c.begin(40, 40, scale, 0);
        c
    }

    #[test]
    fn blend_hits_both_ends() {
        assert_eq!(blend(0x123456, 0xffffff, 0.0), 0x123456);
        assert_eq!(blend(0x123456, 0xabcdef, 1.0), 0xabcdef);
    }

    #[test]
    fn drawing_outside_the_canvas_is_clipped() {
        let mut c = canvas(1.0);
        c.rect(Rect::new(-10.0, -10.0, 500.0, 500.0), 0xffffff, 1.0);
        c.circle((0.0, 0.0), 30.0, 0xff0000);
        c.text("Wide text that leaves the canvas", (-20.0, 39.0), 30.0, 0, Align::Left);
        c.polyline(&[(-50.0, -50.0), (90.0, 90.0)], 2.0, 0x00ff00);
        assert_eq!(c.pixels.len(), 1600);
    }

    #[test]
    fn clip_limits_shapes() {
        let mut c = canvas(1.0);
        c.clip(Rect::new(10.0, 10.0, 5.0, 5.0));
        c.rect(Rect::new(0.0, 0.0, 40.0, 40.0), 0xffffff, 1.0);
        assert_eq!(c.pixels.iter().filter(|p| **p != 0).count(), 25);
    }

    #[test]
    fn hairlines_survive_small_scales() {
        let mut c = canvas(0.25);
        c.rect(Rect::new(0.0, 8.0, 100.0, 1.0), 0xffffff, 1.0);
        assert!(c.pixels.iter().any(|p| *p != 0));
    }

    #[test]
    fn elide_fits_the_requested_width() {
        let c = canvas(1.0);
        let text = c.elide("A very long application name", 13.0, 80.0);
        assert!(text.ends_with('…') && c.text_width(&text, 13.0) <= 80.0);
        assert_eq!(c.elide("curl", 13.0, 80.0), "curl");
    }
}
