//! Where everything sits, in logical points. Drawing and hit-testing share it.

use crate::gfx::Rect;
use crate::model::SortBy;

pub const MARGIN: f32 = 20.0;
pub const ROW: f32 = 28.0;
pub const MIN_SIZE: (f32, f32) = (560.0, 440.0);

const HEADER: f32 = 104.0;
const TIME_AXIS: f32 = 26.0;
const AXIS_GUTTER: f32 = 66.0;
const FOOTER: f32 = 34.0;
const NUMBER_COLUMN: f32 = 98.0;
const BAR_COLUMN: f32 = 150.0;

#[derive(Clone, Copy, Debug)]
pub struct Layout {
    pub width: f32,
    pub plot: Rect,
    pub table_header: Rect,
    pub rows: Rect,
    pub footer: Rect,
    /// Magnitude bar next to the app name; hidden in narrow windows.
    pub bar: Option<Rect>,
}

impl Layout {
    pub fn new(width: f32, height: f32) -> Self {
        let plot_height = (height * 0.27).clamp(96.0, 240.0);
        let plot = Rect::new(MARGIN + AXIS_GUTTER, HEADER, width - 2.0 * MARGIN - AXIS_GUTTER, plot_height);
        let table_header = Rect::new(MARGIN, plot.bottom() + TIME_AXIS + 8.0, width - 2.0 * MARGIN, 26.0);
        let footer = Rect::new(0.0, height - FOOTER, width, FOOTER);
        let rows_top = table_header.bottom() + 2.0;
        let rows = Rect::new(MARGIN, rows_top, table_header.w, (footer.y - rows_top).max(0.0));
        let numbers = width - MARGIN - 3.0 * NUMBER_COLUMN;
        let bar = (width >= 700.0).then(|| Rect::new(numbers - BAR_COLUMN - 4.0, rows.y, BAR_COLUMN, rows.h));
        Self { width, plot, table_header, rows, footer, bar }
    }

    /// Clickable header cell of a column. Numbers are right-aligned to its end.
    pub fn column(&self, column: SortBy) -> Rect {
        let h = self.table_header;
        let number =
            |from_right: f32| Rect::new(h.right() - NUMBER_COLUMN * from_right, h.y, NUMBER_COLUMN, h.h);
        match column {
            SortBy::Name => Rect::new(h.x, h.y, h.w - NUMBER_COLUMN * 3.0, h.h),
            SortBy::Download => number(3.0),
            SortBy::Upload => number(2.0),
            SortBy::Total => number(1.0),
        }
    }

    pub fn name_width(&self) -> f32 {
        let end = self.bar.map_or(self.column(SortBy::Download).x, |b| b.x);
        end - self.rows.x - 24.0
    }

    pub fn row(&self, index: usize, scroll: f32) -> Rect {
        Rect::new(self.rows.x, self.rows.y + index as f32 * ROW - scroll, self.rows.w, ROW)
    }

    pub fn row_at(&self, point: (f32, f32), scroll: f32) -> Option<usize> {
        self.rows.contains(point).then_some(((point.1 - self.rows.y + scroll) / ROW) as usize)
    }

    pub fn max_scroll(&self, count: usize) -> f32 {
        (count as f32 * ROW - self.rows.h).max(0.0)
    }

    /// Button at the right end of the footer.
    pub fn footer_button(&self, width: f32) -> Rect {
        Rect::new(self.width - MARGIN - width, self.footer.y + 6.0, width, 22.0)
    }

    /// "Show all apps" button next to the chart title.
    pub fn clear_button(&self, width: f32) -> Rect {
        Rect::new(self.width - MARGIN - width, 48.0, width, 24.0)
    }
}
