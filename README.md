# Bytewatch

See which apps are using your network, live.

![The Bytewatch window: total speed, a two-minute chart and a list of apps (sample data)](docs/screenshot.png)

- Download and upload speed right now, with a two-minute chart
- Every app sorted by download, upload or session total
- Click an app to see its own chart
- Runs on macOS, Linux and Windows
- **No dependencies.** The window, the text, the drawing and the measuring are
  all in this repository and talk directly to the operating system. The app is
  smaller than 1 MB.

Bytewatch only counts bytes. It does not read, store or send what your apps
transfer, and it makes no network connections itself.

## Install

**macOS and Linux**, with [Homebrew](https://brew.sh):

```sh
brew install bariiss/bytewatch/bytewatch
```

Then run `bytewatch`.

**Windows**: download the `.zip` from the
[latest release](https://github.com/bariiss/bytewatch/releases/latest), unpack
it and open `bytewatch.exe`.

**From source**, with Rust 1.88 or newer:

```sh
cargo install --git https://github.com/bariiss/bytewatch
```

## Use

| Action | Result |
| --- | --- |
| Click an app | Show its chart; click again or press `Esc` to go back |
| Click a column title | Sort by it; click again to reverse |
| Point at the chart | Read the values for that second |
| `Space` | Pause the display (measuring continues) |

`bytewatch --text` prints the same numbers to the terminal.

## What each system allows

| System | Source of per-app numbers | Rights needed |
| --- | --- | --- |
| macOS 12+ | NetworkStatistics, also used by `nettop` | None |
| Windows 10+ | Kernel network events (ETW) | Administrator; Bytewatch offers to restart |
| Linux | Packet headers | `CAP_NET_RAW`, see below |
| Linux, no rights | TCP socket statistics | None, but limited |

Without the rights, the total speed is still correct. On Linux, traffic that
cannot be matched to an app is listed as **Unattributed** instead of being
hidden.

To give Bytewatch full access on Linux without running it as root:

```sh
sudo setcap cap_net_raw,cap_dac_read_search,cap_sys_ptrace+ep "$(readlink -f "$(command -v bytewatch)")"
```

`cap_net_raw` reads packet headers; the other two find out which app owns a
connection when it belongs to another user. Only the measuring threads use these
rights; the window runs without them. On a shared computer, keep in mind that
everyone who can run this file can then see which apps use the network. Repeat
the command after each update.

## Good to know

- The big numbers and the "All apps" chart count everything on Ethernet, Wi-Fi
  and cellular interfaces, including protocol overhead. App numbers on macOS
  and Windows count the data itself, so they add up to slightly less.
- With a VPN, the same data can appear twice in the list: once for the app and
  once for the VPN program that carries it. The total counts it once.
- Traffic between programs on the same computer is not counted.
- NetworkStatistics is not a public macOS interface. If Apple removes it,
  Bytewatch falls back to showing the total only.
- Linux needs X11 or XWayland and a TrueType font. Set `BYTEWATCH_THEME` to
  `light` or `dark` to choose the theme.

## Development

```sh
cargo run --release                        # open the window
cargo test                                 # unit tests
cargo clippy --all-targets                 # lints
cargo run --example preview -- out.png     # draw the window to a file
./packaging/macos/bundle.sh                # build dist/Bytewatch.app
```

```text
src/
  collect/    counters: one module per operating system
  model.rs    rates, history, sorting
  gfx/        shapes, TrueType text, PNG
  ui/         layout, input and drawing, independent of the system
  platform/   native windows: AppKit, Win32, X11
```

All `unsafe` code is in `collect/` and `platform/`, and every block states why
it is sound.

## License

[MIT](LICENSE)
