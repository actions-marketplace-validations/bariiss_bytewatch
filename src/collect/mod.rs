//! Reads traffic counters from the operating system once per second.

pub mod names;

#[cfg(target_os = "linux")]
#[path = "linux/mod.rs"]
mod os;
#[cfg(target_os = "macos")]
#[path = "macos.rs"]
mod os;
#[cfg(windows)]
#[path = "windows.rs"]
mod os;

use crate::model::{Reading, Traffic};
use std::collections::HashMap;
use std::hash::Hash;
use std::time::{Duration, Instant};

const INTERVAL: Duration = Duration::from_secs(1);

/// Shown at the bottom of the window when per-app data is limited.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Notice {
    pub text: &'static str,
    /// Label of a button that asks the platform for more access.
    pub action: Option<&'static str>,
}

pub struct Update {
    pub reading: Reading,
    pub seconds: f64,
    pub notice: Option<Notice>,
}

/// Samples forever on a background thread.
pub fn spawn(on_update: impl Fn(Update) + Send + 'static) {
    std::thread::Builder::new()
        .name("collector".into())
        .spawn(move || run(on_update))
        .expect("could not start the collector thread");
}

pub fn run(on_update: impl Fn(Update)) {
    let mut collector = os::Collector::new();
    let mut last = Instant::now();
    let mut next = last + INTERVAL;
    loop {
        std::thread::sleep(next.saturating_duration_since(Instant::now()));
        let mut reading = collector.sample();
        for (name, _) in &mut reading.apps {
            names::remove_control_characters(name);
        }
        let now = Instant::now();
        on_update(Update { reading, seconds: (now - last).as_secs_f64(), notice: collector.notice() });
        last = now;
        next += INTERVAL;
        if next < now {
            // The machine slept or stalled: do not fire a burst to catch up.
            next = now + INTERVAL;
        }
    }
}

/// Gives up special rights on the calling thread. Call this first in `main`; the
/// collector thread takes back what it needs.
pub fn drop_privileges() -> std::io::Result<()> {
    #[cfg(target_os = "linux")]
    os::privileges::lower()?;
    Ok(())
}

/// Releases system-wide resources that outlive the process.
pub fn shutdown() {
    #[cfg(windows)]
    os::shutdown();
}

/// Converts ever-growing counters into deltas.
#[derive(Debug)]
struct Counters<K> {
    last: HashMap<K, Traffic>,
}

impl<K: Hash + Eq> Counters<K> {
    fn new() -> Self {
        Self { last: HashMap::new() }
    }

    /// Bytes since the previous call. A key seen for the first time is only a
    /// baseline. A counter that went backwards was reset, or wrapped at 32 bits.
    fn delta(&mut self, key: K, now: Traffic) -> Traffic {
        match self.last.insert(key, now) {
            None => Traffic::default(),
            Some(before) => {
                Traffic { rx: counter_delta(before.rx, now.rx), tx: counter_delta(before.tx, now.tx) }
            }
        }
    }
}

fn counter_delta(before: u64, now: u64) -> u64 {
    const WRAP: u64 = 1 << 32;
    if now >= before {
        now - before
    } else if before < WRAP && before > WRAP / 4 * 3 && now < WRAP / 4 {
        now + WRAP - before
    } else {
        now
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_value_is_a_baseline() {
        let mut c = Counters::new();
        assert_eq!(c.delta("en0", Traffic { rx: 500, tx: 50 }), Traffic::default());
        assert_eq!(c.delta("en0", Traffic { rx: 700, tx: 60 }), Traffic { rx: 200, tx: 10 });
    }

    #[test]
    fn handles_resets_and_32_bit_wraps() {
        assert_eq!(counter_delta(1000, 30), 30);
        assert_eq!(counter_delta((1 << 32) - 10, 5), 15);
        assert_eq!(counter_delta(1 << 40, 7), 7);
    }
}
