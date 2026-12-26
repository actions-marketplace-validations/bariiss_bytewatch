//! The window contents: state, input handling and drawing.
//!
//! This module knows nothing about the operating system. A platform window
//! feeds it `Event`s and shows the pixels it renders.

mod layout;
mod theme;

pub use layout::MIN_SIZE;

use crate::collect::{Notice, Update};
use crate::gfx::{Align, Canvas, Color, Font, Rect};
use crate::model::{HISTORY, Model, Rate, Series, SortBy};
use crate::units;
use layout::{Layout, MARGIN, ROW};
use theme::Theme;

pub const TITLE: &str = "Bytewatch";
pub const DEFAULT_SIZE: (f32, f32) = (860.0, 640.0);

const CLEAR_LABEL: &str = "Show all apps";
const COLUMNS: [(SortBy, &str); 4] = [
    (SortBy::Name, "App"),
    (SortBy::Download, "Download"),
    (SortBy::Upload, "Upload"),
    (SortBy::Total, "Session total"),
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    PointerMoved(f32, f32),
    PointerLeft,
    Click(f32, f32),
    /// Positive values move towards the end of the list.
    Scroll(f32),
    Key(Key),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Space,
    Escape,
    Up,
    Down,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Response {
    Nothing,
    Redraw,
    /// The user pressed the notice button (see `Notice::action`).
    RequestAccess,
}

pub struct App {
    canvas: Canvas,
    live: Model,
    /// Snapshot shown while paused; measuring continues in `live`.
    frozen: Option<Model>,
    notice: Option<Notice>,
    sort: SortBy,
    descending: bool,
    selected: Option<String>,
    scroll: f32,
    pointer: Option<(f32, f32)>,
    size: (f32, f32),
}

impl App {
    pub fn new(font: Font) -> Self {
        Self {
            canvas: Canvas::new(font),
            live: Model::default(),
            frozen: None,
            notice: None,
            sort: SortBy::Download,
            descending: true,
            selected: None,
            scroll: 0.0,
            pointer: None,
            size: DEFAULT_SIZE,
        }
    }

    pub fn update(&mut self, update: Update) {
        self.live.apply(update.reading, update.seconds);
        self.notice = update.notice;
    }

    fn model(&self) -> &Model {
        self.frozen.as_ref().unwrap_or(&self.live)
    }

    fn layout(&self) -> Layout {
        Layout::new(self.size.0, self.size.1)
    }

    pub fn handle(&mut self, event: Event) -> Response {
        match event {
            Event::PointerMoved(x, y) => self.pointer = Some((x, y)),
            Event::PointerLeft => self.pointer = None,
            Event::Click(x, y) => return self.click((x, y)),
            Event::Scroll(by) => self.scroll_by(by),
            Event::Key(Key::Space) => {
                self.frozen = if self.frozen.is_some() { None } else { Some(self.live.clone()) };
            }
            Event::Key(Key::Escape) => self.selected = None,
            Event::Key(Key::Up) => self.scroll_by(-ROW),
            Event::Key(Key::Down) => self.scroll_by(ROW),
        }
        Response::Redraw
    }

    fn click(&mut self, at: (f32, f32)) -> Response {
        let layout = self.layout();
        if let Some(action) = self.notice.and_then(|n| n.action)
            && layout.footer_button(self.button_width(action)).contains(at)
        {
            return Response::RequestAccess;
        }
        if self.selected.is_some() && layout.clear_button(self.button_width(CLEAR_LABEL)).contains(at) {
            self.selected = None;
        } else if let Some(&(column, _)) = COLUMNS.iter().find(|(c, _)| layout.column(*c).contains(at)) {
            if self.sort == column {
                self.descending = !self.descending;
            } else {
                self.sort = column;
                self.descending = column != SortBy::Name;
            }
            self.scroll = 0.0;
        } else if let Some(index) = layout.row_at(at, self.scroll) {
            let clicked = self
                .model()
                .sorted(self.sort, self.descending)
                .get(index)
                .map(|(name, _)| (*name).to_owned());
            // Clicking the selected app again goes back to all apps.
            if clicked.is_some() {
                self.selected = if clicked == self.selected { None } else { clicked };
            }
        } else {
            return Response::Nothing;
        }
        Response::Redraw
    }

    fn scroll_by(&mut self, by: f32) {
        self.scroll = (self.scroll + by).clamp(0.0, self.layout().max_scroll(self.model().apps.len()));
    }

    fn button_width(&self, label: &str) -> f32 {
        self.canvas.text_width(label, 12.0) + 24.0
    }

    /// Draws a frame and returns its pixels (0x00RRGGBB, top row first).
    pub fn render(&mut self, width: usize, height: usize, scale: f32, dark: bool) -> &[u32] {
        self.size = (width as f32 / scale, height as f32 / scale);
        self.scroll_by(0.0);
        let layout = self.layout();
        let theme = if dark { theme::DARK } else { theme::LIGHT };
        self.canvas.begin(width, height, scale, theme.surface);

        let model = self.frozen.as_ref().unwrap_or(&self.live);
        let selected = self.selected.as_deref().and_then(|name| model.apps.get_key_value(name));
        let (title, series) = selected.map_or(("All apps", &model.overall), |(n, s)| (n.as_str(), s));
        let mut frame = Frame { canvas: &mut self.canvas, layout, theme, pointer: self.pointer };
        frame.header(title, series, selected.is_some(), self.frozen.is_some());
        frame.chart(series);
        let rows = model.sorted(self.sort, self.descending);
        frame.table(&rows, self.sort, self.descending, self.scroll, self.selected.as_deref());
        frame.footer(self.notice, rows.len());
        frame.chart_tooltip(series);
        &self.canvas.pixels
    }
}

/// Chooses which of the two rates a chart line shows.
type Pick = fn(&Rate) -> f64;

/// Everything needed to draw one frame.
struct Frame<'a> {
    canvas: &'a mut Canvas,
    layout: Layout,
    theme: Theme,
    pointer: Option<(f32, f32)>,
}

impl Frame<'_> {
    fn label(&mut self, text: &str, at: (f32, f32), size: f32, color: Color, align: Align) {
        self.canvas.text(text, at, size, color, align);
    }

    fn hovers(&self, area: Rect) -> bool {
        self.pointer.is_some_and(|p| area.contains(p))
    }

    fn button(&mut self, area: Rect, label: &str) {
        let fill = if self.hovers(area) { self.theme.grid } else { self.theme.raised };
        self.canvas.rounded_rect(area, 6.0, fill, 1.0);
        let center = (area.x + area.w / 2.0, area.y + area.h / 2.0);
        self.label(label, center, 12.0, self.theme.text, Align::Center);
    }

    fn header(&mut self, title: &str, series: &Series, filtered: bool, paused: bool) {
        let t = self.theme;
        let tiles = [
            ("Download", t.download, series.rate.rx, series.total.rx),
            ("Upload", t.upload, series.rate.tx, series.total.tx),
        ];
        for (i, (name, color, rate, total)) in tiles.into_iter().enumerate() {
            let x = MARGIN + i as f32 * 170.0;
            self.canvas.rounded_rect(Rect::new(x, 22.0, 10.0, 10.0), 3.0, color, 1.0);
            self.label(name, (x + 16.0, 27.0), 12.0, t.muted, Align::Left);
            self.label(&units::rate(rate), (x, 53.0), 26.0, t.text, Align::Left);
            let total = format!("{} this session", units::bytes(total as f64));
            self.label(&total, (x, 79.0), 12.0, t.muted, Align::Left);
        }

        let right = self.layout.width - MARGIN;
        let title = self.canvas.elide(title, 15.0, right - 380.0);
        self.label(&title, (right, 27.0), 15.0, t.text, Align::Right);
        if filtered {
            let width = self.canvas.text_width(CLEAR_LABEL, 12.0) + 24.0;
            self.button(self.layout.clear_button(width), CLEAR_LABEL);
        }
        if paused {
            let text = "Paused, press Space to resume";
            self.label(text, (right, 86.0), 12.0, t.text, Align::Right);
        }
    }

    fn point(&self, series: &Series, index: usize, value: f64, top: f64) -> (f32, f32) {
        let plot = self.layout.plot;
        let age = (series.history.len() - 1 - index) as f32;
        let x = plot.right() - age / (HISTORY - 1) as f32 * plot.w;
        (x, plot.bottom() - (value / top) as f32 * plot.h)
    }

    fn chart(&mut self, series: &Series) {
        let (t, plot) = (self.theme, self.layout.plot);
        let step = axis_step(peak(series));
        let top = step * 2.0;
        for i in 0..=2u8 {
            let y = plot.bottom() - f32::from(i) / 2.0 * plot.h;
            self.canvas.rect(Rect::new(plot.x, y, plot.w, 1.0), t.grid, 1.0);
            let text = units::axis_rate(step * f64::from(i));
            self.label(&text, (plot.x - 10.0, y), 11.0, t.muted, Align::Right);
        }
        let axis_y = plot.bottom() + 14.0;
        self.label("2 min ago", (plot.x, axis_y), 11.0, t.muted, Align::Left);
        self.label("1 min ago", (plot.x + plot.w / 2.0, axis_y), 11.0, t.muted, Align::Center);
        self.label("now", (plot.right(), axis_y), 11.0, t.muted, Align::Right);
        if series.history.is_empty() {
            let center = (plot.x + plot.w / 2.0, plot.y + plot.h / 4.0);
            self.label("Measuring…", center, 13.0, t.muted, Align::Center);
            return;
        }

        let lines: [(Color, Pick); 2] = [(t.upload, |r| r.tx), (t.download, |r| r.rx)];
        for (color, value) in lines {
            let points: Vec<_> = series
                .history
                .iter()
                .enumerate()
                .map(|(i, rate)| self.point(series, i, value(rate), top))
                .collect();
            let (first, last) = (points[0], points[points.len() - 1]);
            let mut area = points.clone();
            area.extend([(last.0, plot.bottom()), (first.0, plot.bottom())]);
            self.canvas.polygon(area, color, 0.10);
            self.canvas.polyline(&points, 2.0, color);
            self.marker(last, color);
        }
    }

    fn marker(&mut self, at: (f32, f32), color: Color) {
        self.canvas.circle(at, 6.0, self.theme.surface);
        self.canvas.circle(at, 4.0, color);
    }

    /// Crosshair and values for the second under the pointer.
    fn chart_tooltip(&mut self, series: &Series) {
        let (t, plot) = (self.theme, self.layout.plot);
        let Some((px, _)) = self.pointer.filter(|p| plot.contains(*p)) else { return };
        let age = ((plot.right() - px) / plot.w * (HISTORY - 1) as f32).round() as usize;
        let Some(index) = series.history.len().checked_sub(age + 1) else { return };
        let rate = series.history[index];
        let top = axis_step(peak(series)) * 2.0;
        let (down, up) = (self.point(series, index, rate.rx, top), self.point(series, index, rate.tx, top));
        self.canvas.rect(Rect::new(down.0, plot.y, 1.0, plot.h), t.muted, 0.6);
        self.marker(up, t.upload);
        self.marker(down, t.download);

        let size = (164.0, 72.0);
        let x = if down.0 + 14.0 + size.0 > plot.right() { down.0 - 14.0 - size.0 } else { down.0 + 14.0 };
        let card = Rect::new(x, plot.y + 4.0, size.0, size.1);
        let border = Rect::new(card.x - 1.0, card.y - 1.0, card.w + 2.0, card.h + 2.0);
        self.canvas.rounded_rect(border, 8.0, t.grid, 1.0);
        self.canvas.rounded_rect(card, 7.0, t.surface, 1.0);
        let when = if age == 0 { "Now".to_owned() } else { format!("{age} s ago") };
        self.label(&when, (card.x + 12.0, card.y + 15.0), 11.0, t.muted, Align::Left);
        for (i, (name, color, value)) in
            [("Download", t.download, rate.rx), ("Upload", t.upload, rate.tx)].into_iter().enumerate()
        {
            let y = card.y + 36.0 + i as f32 * 20.0;
            self.canvas.rounded_rect(Rect::new(card.x + 12.0, y - 4.0, 8.0, 8.0), 2.0, color, 1.0);
            self.label(name, (card.x + 26.0, y), 12.0, t.muted, Align::Left);
            self.label(&units::rate(value), (card.right() - 12.0, y), 12.0, t.text, Align::Right);
        }
    }

    fn table(
        &mut self,
        rows: &[(&str, &Series)],
        sort: SortBy,
        descending: bool,
        scroll: f32,
        selected: Option<&str>,
    ) {
        let (t, layout) = (self.theme, self.layout);
        for (column, name) in COLUMNS {
            self.column_header(column, name, (sort == column).then_some(descending));
        }
        let header = layout.table_header;
        self.canvas.rect(Rect::new(header.x, header.bottom(), header.w, 1.0), t.grid, 1.0);
        if rows.is_empty() {
            let at = (layout.width / 2.0, layout.rows.y + 40.0);
            self.label("No app has used the network yet.", at, 13.0, t.muted, Align::Center);
            return;
        }

        // The bar follows the sorted column, so its length always explains the order.
        let (bar_color, magnitude): (Color, fn(&Series) -> f64) = match sort {
            SortBy::Download => (t.download, |s| s.rate.rx),
            SortBy::Upload => (t.upload, |s| s.rate.tx),
            SortBy::Name | SortBy::Total => (t.neutral, |s| (s.total.rx + s.total.tx) as f64),
        };
        let largest = rows.iter().map(|(_, s)| magnitude(s)).fold(0.0, f64::max);

        self.canvas.clip(layout.rows);
        let first = (scroll / ROW) as usize;
        let visible = (layout.rows.h / ROW) as usize + 2;
        for (index, (name, series)) in rows.iter().enumerate().skip(first).take(visible) {
            let row = layout.row(index, scroll);
            let y = row.y + row.h / 2.0;
            let is_selected = selected == Some(*name);
            if is_selected || (self.hovers(row) && self.hovers(layout.rows)) {
                let alpha = if is_selected { 1.0 } else { 0.6 };
                self.canvas.rounded_rect(row, 6.0, t.raised, alpha);
            }
            let shown = self.canvas.elide(name, 13.0, layout.name_width());
            self.label(&shown, (row.x + 8.0, y), 13.0, t.text, Align::Left);
            if let Some(bar) = layout.bar.filter(|_| largest > 0.0) {
                let width = (magnitude(series) / largest) as f32 * bar.w;
                if width >= 0.5 {
                    self.canvas.rounded_rect(
                        Rect::new(bar.x, y - 3.0, width.max(2.0), 6.0),
                        3.0,
                        bar_color,
                        1.0,
                    );
                }
            }
            let total = (series.total.rx + series.total.tx) as f64;
            for (column, text, quiet) in [
                (SortBy::Download, units::rate(series.rate.rx), series.rate.rx < 1.0),
                (SortBy::Upload, units::rate(series.rate.tx), series.rate.tx < 1.0),
                (SortBy::Total, units::bytes(total), false),
            ] {
                let color = if quiet { t.muted } else { t.text };
                let at = (layout.column(column).right() - 8.0, y);
                self.label(&text, at, 13.0, color, Align::Right);
            }
        }
        self.canvas.clip_none();
        self.scrollbar(rows.len(), scroll);
    }

    fn column_header(&mut self, column: SortBy, name: &str, sorted: Option<bool>) {
        let cell = self.layout.column(column);
        let y = cell.y + cell.h / 2.0;
        let active = sorted.is_some() || self.hovers(cell);
        let color = if active { self.theme.text } else { self.theme.muted };
        let (x, align) = if column == SortBy::Name {
            (cell.x + 8.0, Align::Left)
        } else {
            (cell.right() - 8.0, Align::Right)
        };
        self.label(name, (x, y), 12.0, color, align);
        if let Some(descending) = sorted {
            let width = self.canvas.text_width(name, 12.0);
            let x = if align == Align::Left { x + width + 9.0 } else { x - width - 9.0 };
            let tip = if descending { 2.5 } else { -2.5 };
            self.canvas.polygon(vec![(x - 3.5, y - tip), (x + 3.5, y - tip), (x, y + tip)], color, 1.0);
        }
    }

    fn scrollbar(&mut self, count: usize, scroll: f32) {
        let rows = self.layout.rows;
        let max = self.layout.max_scroll(count);
        if max > 0.0 {
            let height = (rows.h * rows.h / (rows.h + max)).max(24.0);
            let y = rows.y + (rows.h - height) * (scroll / max);
            self.canvas.rounded_rect(
                Rect::new(rows.right() + 6.0, y, 4.0, height),
                2.0,
                self.theme.neutral,
                0.6,
            );
        }
    }

    fn footer(&mut self, notice: Option<Notice>, count: usize) {
        let (t, footer) = (self.theme, self.layout.footer);
        self.canvas.rect(Rect::new(0.0, footer.y, footer.w, 1.0), t.grid, 1.0);
        let y = footer.y + footer.h / 2.0 + 0.5;
        let Some(notice) = notice else {
            let apps = if count == 1 { "1 app".to_owned() } else { format!("{count} apps") };
            self.label(&apps, (MARGIN, y), 12.0, t.muted, Align::Left);
            let help = "Click an app to see its chart";
            self.label(help, (footer.w - MARGIN, y), 12.0, t.muted, Align::Right);
            return;
        };
        let mut room = footer.w - 2.0 * MARGIN;
        if let Some(action) = notice.action {
            let width = self.canvas.text_width(action, 12.0) + 24.0;
            self.button(self.layout.footer_button(width), action);
            room -= width + 12.0;
        }
        let text = self.canvas.elide(notice.text, 12.0, room);
        self.label(&text, (MARGIN, y), 12.0, t.text, Align::Left);
    }
}

fn peak(series: &Series) -> f64 {
    series.history.iter().map(|r| r.rx.max(r.tx)).fold(0.0, f64::max)
}

/// Distance between the two gridlines above zero: 1, 2 or 5 times a power of
/// ten, so that twice the step covers `peak`.
fn axis_step(peak: f64) -> f64 {
    let half = (peak / 2.0).max(5_000.0);
    let power = 10f64.powf(half.log10().floor());
    [1.0, 2.0, 5.0, 10.0].into_iter().map(|m| m * power).find(|step| *step >= half).unwrap_or(half)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Reading, Traffic};

    fn app(names: &[&str]) -> App {
        let mut app = App::new(Font::system().expect("a system font"));
        let apps = names
            .iter()
            .enumerate()
            .map(|(i, n)| ((*n).to_owned(), Traffic { rx: 1000 * (i as u64 + 1), tx: 10 }))
            .collect();
        let reading = Reading { total: Traffic { rx: 9000, tx: 90 }, apps, complete: true };
        app.update(Update { reading, seconds: 1.0, notice: None });
        app.render(860, 640, 1.0, true);
        app
    }

    fn center(r: Rect) -> (f32, f32) {
        (r.x + r.w / 2.0, r.y + r.h / 2.0)
    }

    fn click(app: &mut App, r: Rect) -> Response {
        let (x, y) = center(r);
        app.handle(Event::Click(x, y))
    }

    #[test]
    fn axis_steps_are_round_and_cover_the_peak() {
        assert_eq!(axis_step(0.0), 5_000.0);
        assert_eq!(axis_step(10_000.0), 5_000.0);
        assert_eq!(axis_step(11_000.0), 10_000.0);
        assert_eq!(axis_step(7.3e6), 5e6);
        for exponent in 1..12 {
            let peak = 3.7 * 10f64.powi(exponent);
            assert!(axis_step(peak) * 2.0 >= peak);
        }
    }

    #[test]
    fn clicking_a_row_selects_and_clears_it() {
        let mut app = app(&["small", "large"]);
        let row = app.layout().row(0, 0.0);
        click(&mut app, row);
        assert_eq!(app.selected.as_deref(), Some("large"));
        click(&mut app, row);
        assert_eq!(app.selected, None);
    }

    #[test]
    fn clicking_below_the_last_row_keeps_the_selection() {
        let mut app = app(&["only"]);
        let (first, fourth) = (app.layout().row(0, 0.0), app.layout().row(3, 0.0));
        click(&mut app, first);
        click(&mut app, fourth);
        assert_eq!(app.selected.as_deref(), Some("only"));
    }

    #[test]
    fn header_clicks_sort_and_reverse() {
        let mut app = app(&["b", "a"]);
        let cell = app.layout().column(SortBy::Name);
        click(&mut app, cell);
        assert_eq!((app.sort, app.descending), (SortBy::Name, false));
        click(&mut app, cell);
        assert!(app.descending);
    }

    #[test]
    fn pausing_freezes_the_view_but_not_the_measurement() {
        let mut app = app(&["a"]);
        app.handle(Event::Key(Key::Space));
        let total = Traffic { rx: 500, tx: 0 };
        let reading = Reading { total, apps: vec![("a".into(), total)], complete: true };
        app.update(Update { reading, seconds: 1.0, notice: None });
        assert_eq!(app.model().apps["a"].total.rx, 1000);
        app.handle(Event::Key(Key::Space));
        assert_eq!(app.model().apps["a"].total.rx, 1500);
    }

    #[test]
    fn scrolling_stays_within_the_list() {
        let names: Vec<String> = (0..60).map(|i| format!("app {i}")).collect();
        let mut app = app(&names.iter().map(String::as_str).collect::<Vec<_>>());
        app.handle(Event::Scroll(1e9));
        assert_eq!(app.scroll, app.layout().max_scroll(60));
        app.handle(Event::Scroll(-1e9));
        assert_eq!(app.scroll, 0.0);
    }

    #[test]
    fn notice_button_requests_access() {
        let mut app = app(&["a"]);
        app.notice = Some(Notice { text: "Limited", action: Some("Allow") });
        let button = app.layout().footer_button(app.button_width("Allow"));
        assert_eq!(click(&mut app, button), Response::RequestAccess);
    }

    #[test]
    fn renders_at_any_size_and_pointer_position() {
        let mut app = app(&["a", "b"]);
        for (w, h, scale) in [(1, 1, 1.0), (560, 440, 1.0), (1720, 1280, 2.0), (300, 2000, 1.5)] {
            for x in [0.0, 100.0, 400.0, 839.0] {
                app.handle(Event::PointerMoved(x, 150.0));
                assert_eq!(app.render(w, h, scale, false).len(), w * h);
            }
        }
    }
}
