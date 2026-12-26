//! Linux window: speaks X11 directly, which also covers Wayland desktops
//! through XWayland.

mod protocol;

use crate::collect::{self, Update};
use crate::ui::{App, DEFAULT_SIZE, Event, Key, MIN_SIZE, Response, TITLE};
use protocol::{Connection, Message, read_message, u16_at, u32_at};
use std::io;
use std::path::Path;
use std::sync::mpsc;

enum Input {
    Server(Message),
    Disconnected,
    Measured(Update),
}

pub fn run(app: App) -> Result<(), String> {
    Window::open(app).and_then(Window::run).map_err(|error| error.to_string())
}

struct Window {
    app: App,
    x: Connection,
    window: u32,
    gc: u32,
    delete_window: u32,
    keys: Vec<(u8, u32)>,
    size: (u16, u16),
    scale: f32,
    dark: bool,
}

/// What the event loop does after a message.
#[derive(PartialEq, Eq)]
enum Next {
    Wait,
    Redraw,
    Quit,
}

impl Window {
    fn open(app: App) -> io::Result<Self> {
        let mut x = Connection::open()?;
        let resources = x.string_property(x.root(), protocol::RESOURCE_MANAGER).unwrap_or_default();
        let scale = scale_from(&resources);
        let pixels = |points: f32| (points * scale).round() as u16;
        let size = (pixels(DEFAULT_SIZE.0), pixels(DEFAULT_SIZE.1));

        let (protocols, delete_window) = (x.atom("WM_PROTOCOLS")?, x.atom("WM_DELETE_WINDOW")?);
        let (utf8, net_name) = (x.atom("UTF8_STRING")?, x.atom("_NET_WM_NAME")?);
        let keys = x.key_symbols()?;
        let (window, gc) = x.create_window(size.0, size.1)?;
        x.set_text(window, protocol::WM_NAME, protocol::STRING, TITLE)?;
        x.set_text(window, net_name, utf8, TITLE)?;
        x.set_text(window, protocol::WM_CLASS, protocol::STRING, "bytewatch\0bytewatch\0")?;
        x.set_values(window, protocols, protocol::ATOM, &[delete_window])?;
        let mut hints = [0u32; 18];
        hints[0] = 1 << 4; // Only the minimum size is set.
        (hints[5], hints[6]) = (pixels(MIN_SIZE.0).into(), pixels(MIN_SIZE.1).into());
        x.set_values(window, protocol::WM_NORMAL_HINTS, protocol::WM_SIZE_HINTS, &hints)?;
        x.map_window(window)?;
        Ok(Self { app, x, window, gc, delete_window, keys, size, scale, dark: prefers_dark() })
    }

    fn run(mut self) -> io::Result<()> {
        let (sender, inputs) = mpsc::channel();
        let mut reader = self.x.take_reader().ok_or_else(|| io::Error::other("no connection"))?;
        let events = sender.clone();
        std::thread::spawn(move || {
            while let Ok(message) = read_message(&mut reader) {
                if events.send(Input::Server(message)).is_err() {
                    return;
                }
            }
            let _ = events.send(Input::Disconnected);
        });
        collect::spawn(move |update| {
            let _ = sender.send(Input::Measured(update));
        });

        while let Ok(first) = inputs.recv() {
            // Handle everything that is waiting before drawing once.
            let mut dirty = false;
            for input in std::iter::once(first).chain(inputs.try_iter()) {
                match self.handle(input) {
                    Next::Wait => {}
                    Next::Redraw => dirty = true,
                    Next::Quit => return Ok(()),
                }
            }
            if dirty {
                self.draw()?;
            }
        }
        Ok(())
    }

    fn handle(&mut self, input: Input) -> Next {
        let head = match input {
            Input::Disconnected => return Next::Quit,
            Input::Measured(update) => {
                self.app.update(update);
                return Next::Redraw;
            }
            Input::Server(message) => message.head,
        };
        let scale = self.scale;
        let point = || {
            let coordinate = |at| f32::from(u16_at(&head, at).cast_signed()) / scale;
            (coordinate(24), coordinate(26))
        };
        let event = match (head[0] & 0x7f, head[1]) {
            (2, code) => {
                let symbol = self.keys.iter().find(|(c, _)| *c == code).map(|(_, symbol)| *symbol);
                match symbol {
                    Some(0x20) => Event::Key(Key::Space),
                    Some(0xff1b) => Event::Key(Key::Escape),
                    Some(0xff52) => Event::Key(Key::Up),
                    Some(0xff54) => Event::Key(Key::Down),
                    _ => return Next::Wait,
                }
            }
            (4, 1) => Event::Click(point().0, point().1),
            (4, 4) => Event::Scroll(-56.0),
            (4, 5) => Event::Scroll(56.0),
            (6, _) => Event::PointerMoved(point().0, point().1),
            (8, _) => Event::PointerLeft,
            (12, _) => return Next::Redraw,
            (22, _) => {
                let size = (u16_at(&head, 20), u16_at(&head, 22));
                let changed = size != self.size;
                self.size = size;
                return if changed { Next::Redraw } else { Next::Wait };
            }
            (33, _) if u32_at(&head, 12) == self.delete_window => return Next::Quit,
            _ => return Next::Wait,
        };
        if self.app.handle(event) == Response::Nothing { Next::Wait } else { Next::Redraw }
    }

    fn draw(&mut self) -> io::Result<()> {
        let (width, height) = (usize::from(self.size.0), usize::from(self.size.1));
        let pixels = self.app.render(width, height, self.scale, self.dark);
        self.x.put_image(self.window, self.gc, width, pixels)
    }
}

/// Desktop environments publish the chosen scale as "Xft.dpi" (96 = 100%).
fn scale_from(resources: &str) -> f32 {
    let dpi = resources
        .lines()
        .find_map(|line| line.strip_prefix("Xft.dpi:")?.trim().parse::<f32>().ok())
        .filter(|dpi| dpi.is_finite());
    dpi.map_or(1.0, |dpi| (dpi / 96.0).clamp(1.0, 4.0))
}

/// `BYTEWATCH_THEME` wins, then the GTK settings. Dark when nothing is known.
fn prefers_dark() -> bool {
    if let Ok(theme) = std::env::var("BYTEWATCH_THEME") {
        return !theme.eq_ignore_ascii_case("light");
    }
    let Some(home) = std::env::var_os("HOME") else { return true };
    let settings = Path::new(&home).join(".config/gtk-3.0/settings.ini");
    std::fs::read_to_string(settings).map_or(true, |text| gtk_prefers_dark(&text))
}

fn gtk_prefers_dark(settings: &str) -> bool {
    let value = |key: &str| {
        settings.lines().find_map(|line| {
            let (name, value) = line.split_once('=')?;
            (name.trim() == key).then(|| value.trim().to_ascii_lowercase())
        })
    };
    match value("gtk-application-prefer-dark-theme").as_deref() {
        Some("1" | "true") => true,
        Some(_) => value("gtk-theme-name").is_some_and(|name| name.contains("dark")),
        None => value("gtk-theme-name").is_none_or(|name| name.contains("dark")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scale_comes_from_xft_dpi() {
        assert_eq!(scale_from("Xcursor.size:\t24\nXft.dpi:\t192\n"), 2.0);
        assert_eq!(scale_from("Xft.dpi: 60"), 1.0);
        assert_eq!(scale_from(""), 1.0);
    }

    #[test]
    fn gtk_settings_choose_the_theme() {
        assert!(gtk_prefers_dark("gtk-application-prefer-dark-theme=1"));
        assert!(gtk_prefers_dark("gtk-theme-name=Adwaita-dark"));
        assert!(!gtk_prefers_dark("gtk-theme-name=Adwaita"));
        assert!(!gtk_prefers_dark("gtk-application-prefer-dark-theme = false"));
    }
}
