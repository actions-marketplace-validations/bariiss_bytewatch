//! Scan-converts outlines into coverage values using signed-area accumulation.

pub type Point = (f32, f32);

/// A coverage bitmap (0.0 to 1.0) positioned on the pixel grid.
#[derive(Clone, Debug, Default)]
pub struct Coverage {
    pub left: i32,
    pub top: i32,
    pub width: usize,
    pub values: Vec<f32>,
}

/// Rasterises closed outlines. Overlapping outlines with the same winding
/// direction merge into one shape, opposite directions cut holes.
pub fn fill(outlines: &[Vec<Point>]) -> Coverage {
    let points = || outlines.iter().flatten();
    if points().any(|p| !p.0.is_finite() || !p.1.is_finite()) {
        return Coverage::default();
    }
    let bounds = |pick: fn(&Point) -> f32| {
        points().map(pick).fold((f32::MAX, f32::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)))
    };
    let ((x0, x1), (y0, y1)) = (bounds(|p| p.0), bounds(|p| p.1));
    if x0 >= x1 || y0 >= y1 {
        return Coverage::default();
    }

    let (left, top) = (x0.floor(), y0.floor());
    // Two spare columns: an edge may spill one pixel past its right end.
    let width = (x1.ceil() - left) as usize + 2;
    let height = (y1.ceil() - top) as usize;
    let mut area = vec![0.0f32; width * height];
    for outline in outlines {
        let Some(&last) = outline.last() else { continue };
        let mut from = last;
        for &to in outline {
            edge(&mut area, width, (from.0 - left, from.1 - top), (to.0 - left, to.1 - top));
            from = to;
        }
    }
    for row in area.chunks_exact_mut(width) {
        let mut sum = 0.0;
        for value in row {
            sum += *value;
            *value = sum.abs().min(1.0);
        }
    }
    Coverage { left: left as i32, top: top as i32, width, values: area }
}

/// Adds one edge. Every row receives the edge's signed height, split between the
/// pixels it crosses in proportion to the area to its right.
fn edge(area: &mut [f32], width: usize, a: Point, b: Point) {
    if a.1 == b.1 {
        return;
    }
    let (sign, top, bottom) = if a.1 < b.1 { (1.0, a, b) } else { (-1.0, b, a) };
    let slope = (bottom.0 - top.0) / (bottom.1 - top.1);
    let mut x = top.0;
    for (y, row) in area.chunks_exact_mut(width).enumerate().skip(top.1 as usize) {
        let y = y as f32;
        if y >= bottom.1 {
            break;
        }
        let dy = (y + 1.0).min(bottom.1) - y.max(top.1);
        let next = x + slope * dy;
        let (x0, x1) = if x < next { (x, next) } else { (next, x) };
        let x0 = x0.max(0.0);
        let first = x0 as usize;
        let last = (x1.ceil() as usize).max(first + 1);
        let height = dy * sign;
        let mut covered = 0.0;
        for (column, cell) in row.iter_mut().enumerate().take(last + 1).skip(first) {
            // Share of this row's height that lies left of the pixel's right side.
            let done = if column + 1 > last { 1.0 } else { covered_until(x0, x1, column as f32) };
            *cell += height * (done - covered);
            covered = done;
        }
        x = next;
    }
}

/// Average coverage of the pixel starting at `column` for an edge spanning
/// `x0..x1` within one row.
fn covered_until(x0: f32, x1: f32, column: f32) -> f32 {
    let right = column + 1.0;
    if x1 - x0 < 1e-6 {
        return (right - x0).clamp(0.0, 1.0);
    }
    // Integral over the pixel of the fraction of the edge already passed.
    let passed = |x: f32| {
        let t = (x - x0).clamp(0.0, x1 - x0);
        t * t / (2.0 * (x1 - x0)) + (x - x1).max(0.0)
    };
    (passed(right) - passed(column)).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x0: f32, y0: f32, x1: f32, y1: f32) -> Vec<Point> {
        vec![(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
    }

    fn area(c: &Coverage) -> f32 {
        c.values.iter().sum()
    }

    #[test]
    fn area_matches_geometry() {
        assert!((area(&fill(&[rect(1.25, 2.5, 4.75, 5.0)])) - 8.75).abs() < 1e-3);
        let triangle = vec![(0.3, 0.2), (9.1, 3.7), (2.4, 8.8)];
        let expected = ((9.1f32 - 0.3) * (8.8 - 0.2) - (2.4 - 0.3) * (3.7 - 0.2)).abs() / 2.0;
        assert!((area(&fill(&[triangle])) - expected).abs() < 1e-2);
    }

    #[test]
    fn partial_pixels_get_partial_coverage() {
        let c = fill(&[rect(0.5, 0.0, 2.0, 1.0)]);
        assert!((c.values[0] - 0.5).abs() < 1e-5);
        assert!((c.values[1] - 1.0).abs() < 1e-5);
        assert!(c.values[2].abs() < 1e-5);
    }

    #[test]
    fn same_direction_merges_and_opposite_direction_cuts() {
        let outer = rect(0.0, 0.0, 10.0, 10.0);
        let inner = rect(2.0, 2.0, 5.0, 5.0);
        assert!((area(&fill(&[outer.clone(), inner.clone()])) - 100.0).abs() < 1e-2);
        let hole: Vec<_> = inner.into_iter().rev().collect();
        assert!((area(&fill(&[outer, hole])) - 91.0).abs() < 1e-2);
    }

    #[test]
    fn degenerate_input_is_empty() {
        assert_eq!(fill(&[]).width, 0);
        assert_eq!(fill(&[vec![(1.0, 1.0), (5.0, 1.0)]]).width, 0);
        assert_eq!(fill(&[vec![(f32::NAN, 1.0), (5.0, 3.0), (1.0, 2.0)]]).width, 0);
    }
}
