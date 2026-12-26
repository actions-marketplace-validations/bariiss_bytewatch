//! Turns raw readings into rates, history and session totals.

use std::collections::{HashMap, VecDeque};
use std::ops::AddAssign;

/// Samples kept for the chart, one per second.
pub const HISTORY: usize = 120;

/// Row that carries traffic the platform could not tie to an app.
pub const UNATTRIBUTED: &str = "Unattributed";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Traffic {
    pub rx: u64,
    pub tx: u64,
}

impl Traffic {
    pub fn is_zero(self) -> bool {
        self.rx == 0 && self.tx == 0
    }

    pub fn saturating_sub(self, other: Self) -> Self {
        Self { rx: self.rx.saturating_sub(other.rx), tx: self.tx.saturating_sub(other.tx) }
    }
}

impl AddAssign for Traffic {
    fn add_assign(&mut self, other: Self) {
        self.rx += other.rx;
        self.tx += other.tx;
    }
}

/// Bytes per second.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rate {
    pub rx: f64,
    pub tx: f64,
}

/// Bytes moved since the previous reading.
#[derive(Clone, Debug, Default)]
pub struct Reading {
    /// Measured on the physical network interfaces.
    pub total: Traffic,
    pub apps: Vec<(String, Traffic)>,
    /// False when the platform cannot see every app. The gap between `total`
    /// and `apps` is then reported as unattributed instead of being hidden.
    pub complete: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Series {
    pub rate: Rate,
    pub total: Traffic,
    pub history: VecDeque<Rate>,
}

impl Series {
    fn push(&mut self, delta: Traffic, seconds: f64) {
        self.rate = Rate { rx: delta.rx as f64 / seconds, tx: delta.tx as f64 / seconds };
        self.total += delta;
        if self.history.len() == HISTORY {
            self.history.pop_front();
        }
        self.history.push_back(self.rate);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortBy {
    Name,
    Download,
    Upload,
    Total,
}

#[derive(Clone, Debug, Default)]
pub struct Model {
    pub overall: Series,
    pub apps: HashMap<String, Series>,
}

impl Model {
    pub fn apply(&mut self, reading: Reading, seconds: f64) {
        let seconds = seconds.max(0.001);
        let mut deltas: HashMap<String, Traffic> = HashMap::new();
        let mut attributed = Traffic::default();
        for (name, delta) in reading.apps {
            attributed += delta;
            *deltas.entry(name).or_default() += delta;
        }
        if !reading.complete {
            let rest = reading.total.saturating_sub(attributed);
            *deltas.entry(UNATTRIBUTED.to_owned()).or_default() += rest;
        }

        self.overall.push(reading.total, seconds);
        for (name, series) in &mut self.apps {
            series.push(deltas.remove(name).unwrap_or_default(), seconds);
        }
        for (name, delta) in deltas {
            if !delta.is_zero() {
                self.apps.entry(name).or_default().push(delta, seconds);
            }
        }
    }

    /// Apps in display order. Ties fall back to session total, then name, so
    /// idle rows do not jump around between refreshes.
    pub fn sorted(&self, by: SortBy, descending: bool) -> Vec<(&str, &Series)> {
        let mut rows: Vec<_> = self.apps.iter().map(|(n, s)| (n.as_str(), s)).collect();
        let sum = |s: &Series| s.total.rx + s.total.tx;
        rows.sort_by(|(an, a), (bn, b)| {
            let primary = match by {
                SortBy::Name => an.to_lowercase().cmp(&bn.to_lowercase()),
                SortBy::Download => a.rate.rx.total_cmp(&b.rate.rx),
                SortBy::Upload => a.rate.tx.total_cmp(&b.rate.tx),
                SortBy::Total => sum(a).cmp(&sum(b)),
            };
            let primary = if descending { primary.reverse() } else { primary };
            primary.then_with(|| sum(b).cmp(&sum(a))).then_with(|| an.cmp(bn))
        });
        rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(rx: u64, tx: u64) -> Traffic {
        Traffic { rx, tx }
    }

    fn reading(total: Traffic, apps: &[(&str, Traffic)], complete: bool) -> Reading {
        let apps = apps.iter().map(|(n, d)| ((*n).to_owned(), *d)).collect();
        Reading { total, apps, complete }
    }

    #[test]
    fn rates_use_elapsed_time_and_totals_accumulate() {
        let mut m = Model::default();
        m.apply(reading(t(4000, 200), &[("curl", t(4000, 200))], true), 2.0);
        m.apply(reading(t(1000, 0), &[("curl", t(1000, 0))], true), 1.0);
        let curl = &m.apps["curl"];
        assert_eq!(curl.history[0], Rate { rx: 2000.0, tx: 100.0 });
        assert_eq!(curl.rate, Rate { rx: 1000.0, tx: 0.0 });
        assert_eq!(curl.total, t(5000, 200));
        assert_eq!(m.overall.total, t(5000, 200));
    }

    #[test]
    fn processes_with_the_same_name_are_merged() {
        let mut m = Model::default();
        m.apply(reading(t(30, 0), &[("Chrome", t(10, 0)), ("Chrome", t(20, 0))], true), 1.0);
        assert_eq!(m.apps["Chrome"].total, t(30, 0));
    }

    #[test]
    fn idle_apps_drop_to_zero_and_silent_apps_are_not_listed() {
        let mut m = Model::default();
        m.apply(reading(t(10, 0), &[("a", t(10, 0)), ("silent", t(0, 0))], true), 1.0);
        m.apply(reading(t(0, 0), &[], true), 1.0);
        assert_eq!(m.apps["a"].rate, Rate::default());
        assert_eq!(m.apps["a"].history.len(), 2);
        assert!(!m.apps.contains_key("silent"));
    }

    #[test]
    fn incomplete_readings_report_the_gap() {
        let mut m = Model::default();
        m.apply(reading(t(100, 50), &[("a", t(60, 70))], false), 1.0);
        assert_eq!(m.apps[UNATTRIBUTED].total, t(40, 0));
    }

    #[test]
    fn history_is_bounded() {
        let mut m = Model::default();
        for _ in 0..HISTORY + 5 {
            m.apply(reading(t(1, 1), &[("a", t(1, 1))], true), 1.0);
        }
        assert_eq!(m.overall.history.len(), HISTORY);
        assert_eq!(m.apps["a"].history.len(), HISTORY);
    }

    #[test]
    fn sorts_by_column_with_stable_ties() {
        let mut m = Model::default();
        m.apply(reading(t(0, 0), &[("b", t(5, 9)), ("a", t(5, 1)), ("C", t(1, 90))], true), 1.0);
        let names = |by, desc| m.sorted(by, desc).iter().map(|r| r.0).collect::<Vec<_>>();
        assert_eq!(names(SortBy::Download, true), ["b", "a", "C"]);
        assert_eq!(names(SortBy::Upload, true), ["C", "b", "a"]);
        assert_eq!(names(SortBy::Name, false), ["a", "b", "C"]);
        assert_eq!(names(SortBy::Total, false), ["a", "b", "C"]);
    }
}
