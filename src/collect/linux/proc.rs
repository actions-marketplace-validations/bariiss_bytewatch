//! What `/proc` and `/sys` say about sockets, processes and interfaces.

use super::{Inode, Port, TCP, UDP};
use crate::collect::names;
use crate::model::Traffic;
use std::collections::{HashMap, HashSet};
use std::fs;

/// Open sockets by protocol and local port.
pub fn open_ports() -> HashMap<Port, Vec<Inode>> {
    let mut found: HashMap<_, Vec<_>> = HashMap::new();
    for (file, protocol) in [("tcp", TCP), ("tcp6", TCP), ("udp", UDP), ("udp6", UDP)] {
        let table = fs::read_to_string(format!("/proc/net/{file}")).unwrap_or_default();
        for (port, inode) in table.lines().skip(1).filter_map(socket_line) {
            found.entry((protocol, port)).or_default().push(inode);
        }
    }
    found
}

/// Local port and inode of a line in `/proc/net/tcp` or `/proc/net/udp`.
fn socket_line(line: &str) -> Option<(u16, Inode)> {
    let mut fields = line.split_ascii_whitespace();
    let port = u16::from_str_radix(fields.nth(1)?.rsplit(':').next()?, 16).ok()?;
    let inode = fields.nth(7)?.parse().ok()?;
    (inode != 0).then_some((port, inode))
}

/// App names by socket inode, for every process we may look into.
pub fn socket_owners() -> HashMap<Inode, String> {
    let mut owners = HashMap::new();
    for process in fs::read_dir("/proc").into_iter().flatten().flatten() {
        let path = process.path();
        if !process.file_name().to_string_lossy().starts_with(|c: char| c.is_ascii_digit()) {
            continue;
        }
        let mut name = None;
        for descriptor in fs::read_dir(path.join("fd")).into_iter().flatten().flatten() {
            let Ok(target) = fs::read_link(descriptor.path()) else { continue };
            let inode = target
                .to_str()
                .and_then(|t| t.strip_prefix("socket:[")?.strip_suffix(']')?.parse::<Inode>().ok());
            if let Some(inode) = inode {
                let name = name.get_or_insert_with(|| process_name(&path));
                owners.insert(inode, name.clone());
            }
        }
    }
    owners
}

fn process_name(process: &std::path::Path) -> String {
    let command = || Some(fs::read_to_string(process.join("comm")).ok()?.trim().to_owned());
    fs::read_link(process.join("exe"))
        .ok()
        .and_then(|exe| names::from_path(&exe.to_string_lossy()))
        .or_else(command)
        .unwrap_or_else(|| "Unknown".to_owned())
}

/// Names of the interfaces that carry traffic off this machine. Bridges and
/// tunnels are skipped because their traffic also crosses a physical one.
fn interface_names() -> Vec<String> {
    let all: Vec<String> = fs::read_dir("/sys/class/net")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| name != "lo")
        .collect();
    let physical: HashSet<&String> = all
        .iter()
        .filter(|name| fs::exists(format!("/sys/class/net/{name}/device")).unwrap_or(false))
        .collect();
    if physical.is_empty() {
        return all; // Containers only have virtual interfaces.
    }
    // Cloud machines can expose one card twice, with the fast path attached to
    // the main interface. The main one already counts both.
    let attached = |name: &str| {
        let master = fs::read_link(format!("/sys/class/net/{name}/master")).ok();
        let master = master.as_deref().and_then(|path| path.file_name()?.to_str());
        master.is_some_and(|master| physical.iter().any(|other| *other == master))
    };
    physical.iter().filter(|name| !attached(name)).map(|name| (*name).clone()).collect()
}

pub fn interfaces() -> Vec<(String, Traffic)> {
    let counter = |name: &str, file: &str| {
        fs::read_to_string(format!("/sys/class/net/{name}/statistics/{file}")).ok()?.trim().parse().ok()
    };
    interface_names()
        .into_iter()
        .filter_map(|name| {
            let traffic = Traffic { rx: counter(&name, "rx_bytes")?, tx: counter(&name, "tx_bytes")? };
            Some((name, traffic))
        })
        .collect()
}

pub fn interface_indexes() -> HashSet<i32> {
    interface_names()
        .iter()
        .filter_map(|name| {
            fs::read_to_string(format!("/sys/class/net/{name}/ifindex")).ok()?.trim().parse().ok()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_proc_net_lines() {
        let line = "   1: 0100007F:1F90 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 34567 1";
        assert_eq!(socket_line(line), Some((8080, 34567)));
        assert_eq!(socket_line("garbage"), None);
    }
}
