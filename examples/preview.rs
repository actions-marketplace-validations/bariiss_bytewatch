//! Renders the window with made-up traffic to a PNG file.
//!
//! Usage: cargo run --example preview -- out.png [light|dark] [WIDTHxHEIGHT]

use bytewatch::collect::{Notice, Update};
use bytewatch::gfx::{Font, png};
use bytewatch::model::{Reading, Traffic};
use bytewatch::ui::{App, Event};

fn main() {
    let mut args = std::env::args().skip(1);
    let path = args.next().unwrap_or_else(|| "preview.png".into());
    let dark = args.next().is_none_or(|mode| mode != "light");
    let size = args.next().unwrap_or_else(|| "860x640".into());
    let (width, height): (usize, usize) = size
        .split_once('x')
        .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
        .expect("size must look like 860x640");

    let mut app = App::new(Font::system().expect("no usable TrueType font found"));
    let profile: [(&str, f64, f64, f64); 12] = [
        ("Web Browser", 4.2e6, 1.6e5, 9.0),
        ("Video Call", 1.4e6, 1.1e6, 31.0),
        ("Cloud Backup", 3.0e4, 2.3e6, 23.0),
        ("Music Player", 3.2e5, 6.0e3, 7.0),
        ("Package Manager", 2.6e6, 4.0e4, 47.0),
        ("Mail", 2.4e4, 3.0e3, 13.0),
        ("Chat", 9.0e3, 5.0e3, 5.0),
        ("Code Editor", 1.2e4, 8.0e3, 17.0),
        ("Notes", 900.0, 300.0, 11.0),
        ("sshd", 600.0, 1.0e3, 3.0),
        ("Time Sync", 90.0, 90.0, 19.0),
        ("Printer Service", 1.0, 0.0, 2.0),
    ];
    for second in 0..120 {
        let mut total = Traffic::default();
        let mut apps = Vec::new();
        for (i, (name, rx, tx, period)) in profile.iter().enumerate() {
            let phase = f64::from(second) / period + i as f64;
            let wave = (phase.sin() * 0.5 + 0.5).powi(2) + 0.1 * (phase * 5.3).cos().abs();
            let delta = Traffic { rx: (rx * wave) as u64, tx: (tx * wave) as u64 };
            total += delta;
            apps.push(((*name).to_owned(), delta));
        }
        let notice = (width < 700).then_some(Notice {
            text: "Example of a notice that explains limited per-app data.",
            action: Some("Allow access"),
        });
        app.update(Update { reading: Reading { total, apps, complete: true }, seconds: 1.0, notice });
    }
    app.handle(Event::PointerMoved(width as f32 * 0.62, 180.0));

    let pixels = app.render(width * 2, height * 2, 2.0, dark);
    let rgba: Vec<u8> =
        pixels.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8, 255]).collect();
    std::fs::write(&path, png::encode(width as u32 * 2, height as u32 * 2, &rgba)).expect("could not write");
    println!("wrote {path}");
}
