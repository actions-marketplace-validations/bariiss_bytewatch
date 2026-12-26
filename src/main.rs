#![cfg_attr(windows, windows_subsystem = "windows")]

use bytewatch::gfx::Font;
use bytewatch::model::{Model, SortBy};
use bytewatch::{collect, platform, ui, units};
use std::cell::RefCell;
use std::process::ExitCode;

const HELP: &str = "\
Bytewatch: see which apps are using your network, live.

Usage: bytewatch [OPTION]

  (no option)    Open the window
  --text         Print live usage to the terminal
  --version      Print the version
  --help         Print this help";

fn main() -> ExitCode {
    if let Err(error) = collect::drop_privileges() {
        platform::fail(&format!("could not drop privileges: {error}"));
        return ExitCode::FAILURE;
    }
    platform::harden();
    // macOS may add its own "-psn_…" argument when an app is opened from Finder.
    let argument = std::env::args().nth(1).filter(|a| !a.starts_with("-psn"));
    if argument.is_some() {
        platform::attach_console();
    }
    match argument.as_deref() {
        None => match open_window() {
            Ok(()) => ExitCode::SUCCESS,
            Err(message) => {
                platform::fail(&message);
                ExitCode::FAILURE
            }
        },
        Some("--text") => {
            print_usage();
            ExitCode::SUCCESS
        }
        Some("--version" | "-V") => {
            println!("bytewatch {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Some("--help" | "-h") => {
            println!("{HELP}");
            ExitCode::SUCCESS
        }
        Some(other) => {
            eprintln!("bytewatch: unknown option '{other}'\n\n{HELP}");
            ExitCode::from(2)
        }
    }
}

fn open_window() -> Result<(), String> {
    let font = Font::system().ok_or("no usable TrueType font found; install one such as DejaVu Sans")?;
    platform::run(ui::App::new(font))
}

fn print_usage() {
    let model = RefCell::new(Model::default());
    let shown_notice = RefCell::new(None);
    collect::run(|update| {
        if update.notice != shown_notice.replace(update.notice)
            && let Some(notice) = update.notice
        {
            eprintln!("Note: {}", notice.text);
        }
        let mut model = model.borrow_mut();
        model.apply(update.reading, update.seconds);
        let (rate, total) = (model.overall.rate, model.overall.total);
        let row = |name: &str, down: String, up: String, total: String| {
            println!("{name:<32.32} {down:>12} {up:>12} {total:>14}");
        };
        row("App", "Download".into(), "Upload".into(), "Session total".into());
        row(
            "All apps",
            units::rate(rate.rx),
            units::rate(rate.tx),
            units::bytes((total.rx + total.tx) as f64),
        );
        for (name, series) in model.sorted(SortBy::Total, true).into_iter().take(10) {
            let total = units::bytes((series.total.rx + series.total.tx) as f64);
            row(name, units::rate(series.rate.rx), units::rate(series.rate.tx), total);
        }
        println!();
    });
}
