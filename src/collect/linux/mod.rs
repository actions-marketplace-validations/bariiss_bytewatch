//! Linux: per-app counters straight from the kernel.
//!
//! With `CAP_NET_RAW` every packet header is seen. Without it, the kernel's TCP
//! socket statistics are used, which miss UDP and very short connections.
//! Either way, whatever cannot be tied to an app is reported as unattributed.

mod packets;
pub mod privileges;
mod proc;
mod sockets;

use super::{Counters, Notice};
use crate::model::{Reading, Traffic};
use packets::Capture;
use sockets::SocketCounters;
use std::collections::HashMap;
use std::ffi::c_int;
use std::io;
use std::os::fd::{FromRawFd, OwnedFd};

unsafe extern "C" {
    fn socket(domain: c_int, kind: c_int, protocol: c_int) -> c_int;
}

const SOCK_DGRAM: c_int = 2;
const TCP: u8 = 6;
const UDP: u8 = 17;

/// Socket inode number, as shown in `/proc`.
type Inode = u64;
/// Protocol and local port.
type Port = (u8, u16);

const LIMITED: Notice = Notice {
    text: "Limited view: UDP, short connections and other users' apps are Unattributed. See the README.",
    action: None,
};

enum Source {
    Packets(Capture),
    Sockets { counters: SocketCounters, owners: HashMap<Inode, String> },
}

pub struct Collector {
    source: Source,
    interfaces: Counters<String>,
}

impl Collector {
    pub fn new() -> Self {
        // Failing leaves the limited view, which says so on screen.
        let _ = privileges::raise();
        let source = Capture::start().map_or_else(
            |_| Source::Sockets { counters: SocketCounters::default(), owners: HashMap::new() },
            Source::Packets,
        );
        let mut this = Self { source, interfaces: Counters::new() };
        this.sample(); // Sets the baseline.
        this
    }

    pub fn sample(&mut self) -> Reading {
        let apps = match &mut self.source {
            Source::Packets(capture) => capture.sample(),
            Source::Sockets { counters, owners } => {
                let active = counters.sample();
                if active.iter().any(|(inode, _)| !owners.contains_key(inode)) {
                    *owners = proc::socket_owners();
                }
                active.into_iter().filter_map(|(inode, t)| Some((owners.get(&inode)?.clone(), t))).collect()
            }
        };
        let mut total = Traffic::default();
        for (name, now) in proc::interfaces() {
            total += self.interfaces.delta(name, now);
        }
        Reading { total, apps, complete: false }
    }

    pub fn notice(&self) -> Option<Notice> {
        matches!(self.source, Source::Sockets { .. }).then_some(LIMITED)
    }
}

fn open_socket(domain: c_int, kind: c_int, protocol: c_int) -> io::Result<OwnedFd> {
    const SOCK_CLOEXEC: c_int = 0o2_000_000;
    // SAFETY: plain system call without pointers.
    let fd = unsafe { socket(domain, kind | SOCK_CLOEXEC, protocol) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `fd` was just created and nobody else owns it.
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}
