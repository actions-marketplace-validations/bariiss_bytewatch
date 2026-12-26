//! Windows: per-app counters from the kernel's network events (ETW) and
//! interface totals from the IP Helper API.
//!
//! Windows only lets administrators listen to these events. Without that right
//! Bytewatch shows totals and offers to restart as administrator.

use super::{Counters, Notice, names};
use crate::model::{Reading, Traffic};
use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};

const ERROR_ACCESS_DENIED: u32 = 5;
const EVENT_TRACE_CONTROL_STOP: u32 = 1;

/// Microsoft-Windows-Kernel-Network, {7DD42A49-5329-4832-8DFD-43D979153A88}
const KERNEL_NETWORK: Guid =
    Guid(0x7dd4_2a49, 0x5329, 0x4832, [0x8d, 0xfd, 0x43, 0xd9, 0x79, 0x15, 0x3a, 0x88]);

/// Microsoft-Windows-Kernel-Process, {22FB2CD6-0E7B-422B-A0C7-2FAD1FD0E716}
const KERNEL_PROCESS: Guid =
    Guid(0x22fb_2cd6, 0x0e7b, 0x422b, [0xa0, 0xc7, 0x2f, 0xad, 0x1f, 0xd0, 0xe7, 0x16]);

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq)]
struct Guid(u32, u16, u16, [u8; 8]);

#[link(name = "advapi32")]
unsafe extern "system" {
    fn StartTraceW(session: *mut u64, name: *const u16, properties: *mut c_void) -> u32;
    fn ControlTraceW(session: u64, name: *const u16, properties: *mut c_void, control: u32) -> u32;
    fn EnableTraceEx2(
        session: u64,
        provider: *const Guid,
        control: u32,
        level: u8,
        match_any: u64,
        match_all: u64,
        timeout: u32,
        parameters: *const c_void,
    ) -> u32;
    fn OpenTraceW(log_file: *mut c_void) -> u64;
    fn ProcessTrace(handles: *const u64, count: u32, start: *const c_void, end: *const c_void) -> u32;
}

#[link(name = "iphlpapi")]
unsafe extern "system" {
    fn GetIfTable2(table: *mut *mut u8) -> u32;
    fn FreeMibTable(table: *mut u8);
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
    fn CloseHandle(handle: *mut c_void) -> i32;
    fn QueryFullProcessImageNameW(process: *mut c_void, flags: u32, name: *mut u16, len: *mut u32) -> i32;
}

/// What the event thread hands to the collector.
#[derive(Default)]
struct Events {
    traffic: HashMap<u32, Traffic>,
    /// Programs started while we are running. Events arrive late, so a short
    /// program may be gone before anyone could ask Windows for its name.
    started: HashMap<u32, String>,
    ended: Vec<u32>,
}

static EVENTS: LazyLock<Mutex<Events>> = LazyLock::new(Mutex::default);

fn events() -> MutexGuard<'static, Events> {
    EVENTS.lock().unwrap_or_else(PoisonError::into_inner)
}

pub struct Collector {
    /// Windows error code when the event session could not be started.
    session: Result<(), u32>,
    interfaces: Counters<AdapterKey>,
    names: HashMap<u32, String>,
    /// Processes that ended before the previous sample.
    ended: Vec<u32>,
}

impl Collector {
    pub fn new() -> Self {
        let mut this = Self {
            session: start_session(),
            interfaces: Counters::new(),
            names: HashMap::new(),
            ended: Vec::new(),
        };
        this.sample(); // Sets the baseline.
        this
    }

    pub fn sample(&mut self) -> Reading {
        let (traffic, ended) = {
            let mut events = events();
            self.names.extend(events.started.drain());
            (std::mem::take(&mut events.traffic), std::mem::take(&mut events.ended))
        };
        let apps = traffic
            .into_iter()
            .map(|(pid, traffic)| {
                let name = self.names.entry(pid).or_insert_with(|| process_name(pid));
                (name.clone(), traffic)
            })
            .collect();
        // Names stay for one more sample, for events that arrive late.
        for pid in std::mem::replace(&mut self.ended, ended) {
            self.names.remove(&pid);
        }
        let mut total = Traffic::default();
        for (adapter, now) in physical_interfaces() {
            total += self.interfaces.delta(adapter, now);
        }
        // Events arrive up to a second after the interface counters, so a gap
        // between the two is only meaningful when there are no events at all.
        Reading { total, apps, complete: self.session.is_ok() }
    }

    pub fn notice(&self) -> Option<Notice> {
        match self.session {
            Ok(()) => None,
            Err(ERROR_ACCESS_DENIED) => Some(Notice {
                text: "Windows shows per-app traffic to administrators only.",
                action: Some("Restart as administrator"),
            }),
            Err(_) => Some(Notice {
                text: "Windows did not start the network event session. Showing totals only.",
                action: None,
            }),
        }
    }
}

/// Ends the event session, which would otherwise outlive the process.
pub fn shutdown() {
    let mut properties = SessionProperties::new();
    let name = session_name();
    // SAFETY: valid name and a correctly sized properties buffer.
    unsafe { ControlTraceW(0, name.as_ptr(), properties.as_mut_ptr(), EVENT_TRACE_CONTROL_STOP) };
}

fn session_name() -> Vec<u16> {
    "Bytewatch\0".encode_utf16().collect()
}

/// `EVENT_TRACE_PROPERTIES` (120 bytes) followed by room for the session name.
#[repr(C, align(8))]
struct SessionProperties([u8; Self::SIZE]);

impl SessionProperties {
    const HEADER: usize = 120;
    const SIZE: usize = Self::HEADER + 256;

    fn new() -> Self {
        const WNODE_FLAG_TRACED_GUID: u32 = 0x0002_0000;
        const REAL_TIME_MODE: u32 = 0x100;
        let mut this = Self([0; Self::SIZE]);
        let mut set = |at: usize, value: u32| this.0[at..at + 4].copy_from_slice(&value.to_ne_bytes());
        set(0, Self::SIZE as u32); // Wnode.BufferSize
        set(40, 1); // Wnode.ClientContext: performance counter clock
        set(44, WNODE_FLAG_TRACED_GUID);
        set(48, 64); // BufferSize in KB
        set(52, 16); // MinimumBuffers
        set(56, 64); // MaximumBuffers
        set(64, REAL_TIME_MODE);
        set(68, 1); // FlushTimer in seconds
        set(116, Self::HEADER as u32); // LoggerNameOffset
        this
    }

    fn as_mut_ptr(&mut self) -> *mut c_void {
        self.0.as_mut_ptr().cast()
    }
}

/// `EVENT_TRACE_LOGFILEW`, addressed by field offset.
#[repr(C, align(8))]
struct LogFile([u8; 448]);

fn start_session() -> Result<(), u32> {
    const ENABLE_PROVIDER: u32 = 1;
    const LEVEL_INFORMATION: u8 = 4;
    const IPV4_AND_IPV6: u64 = 0x10 | 0x20;
    const PROCESSES: u64 = 0x10;
    const INVALID_TRACE: u64 = u64::MAX;
    const REAL_TIME_EVENT_RECORDS: u32 = 0x100 | 0x1000_0000;

    shutdown(); // A crashed instance may have left its session behind.
    let mut name = session_name();
    let mut session = 0u64;
    let mut properties = SessionProperties::new();
    // SAFETY: valid name, output handle and properties buffer.
    let status = unsafe { StartTraceW(&mut session, name.as_ptr(), properties.as_mut_ptr()) };
    if status != 0 {
        return Err(status);
    }
    let enable = |provider: &Guid, keywords: u64| {
        // SAFETY: `session` was started above and `provider` is a valid GUID.
        unsafe {
            EnableTraceEx2(session, provider, ENABLE_PROVIDER, LEVEL_INFORMATION, keywords, 0, 0, null())
        }
    };
    // Without process events only the names of very short programs are lost.
    enable(&KERNEL_PROCESS, PROCESSES);
    let status = enable(&KERNEL_NETWORK, IPV4_AND_IPV6);
    if status != 0 {
        shutdown();
        return Err(status);
    }

    let callback: unsafe extern "system" fn(*const u8) = on_event;
    let mut log = LogFile([0; 448]);
    log.0[8..16].copy_from_slice(&(name.as_mut_ptr() as usize as u64).to_ne_bytes()); // LoggerName
    log.0[28..32].copy_from_slice(&REAL_TIME_EVENT_RECORDS.to_ne_bytes()); // ProcessTraceMode
    log.0[424..432].copy_from_slice(&(callback as usize as u64).to_ne_bytes()); // EventRecordCallback
    // SAFETY: `log` has the documented layout and `name` outlives the call.
    let trace = unsafe { OpenTraceW(log.0.as_mut_ptr().cast()) };
    if trace == INVALID_TRACE {
        let error = std::io::Error::last_os_error().raw_os_error().unwrap_or(-1);
        shutdown();
        return Err(error.cast_unsigned());
    }
    // `ProcessTrace` blocks and calls `on_event` until the session ends.
    // SAFETY: `trace` is a valid handle owned by the new thread.
    std::thread::spawn(move || unsafe { ProcessTrace(&trace, 1, null(), null()) });
    Ok(())
}

/// Receives one `EVENT_RECORD`.
unsafe extern "system" fn on_event(record: *const u8) {
    const PROVIDER: usize = 24;
    const EVENT_ID: usize = 40;
    const USER_DATA_LENGTH: usize = 86;
    const USER_DATA: usize = 96;
    // SAFETY: the system passes a valid EVENT_RECORD (112 bytes) whose data
    // pointer covers `UserDataLength` bytes during the callback.
    let (provider, id, data) = unsafe {
        let provider = record.add(PROVIDER).cast::<Guid>().read_unaligned();
        let id = record.add(EVENT_ID).cast::<u16>().read_unaligned();
        let len = record.add(USER_DATA_LENGTH).cast::<u16>().read_unaligned();
        let data = record.add(USER_DATA).cast::<*const u8>().read_unaligned();
        if data.is_null() {
            return;
        }
        (provider, id, std::slice::from_raw_parts(data, usize::from(len)))
    };
    if provider == KERNEL_NETWORK {
        if let Some((pid, traffic)) = transfer(id, data) {
            *events().traffic.entry(pid).or_default() += traffic;
        }
    } else if provider == KERNEL_PROCESS {
        const STARTED: u16 = 1;
        const ENDED: u16 = 2;
        let Some(pid) = u32_at(data, 0) else { return };
        match id {
            STARTED => {
                if let Some(name) = image_path(data).and_then(|path| names::from_path(&path)) {
                    events().started.insert(pid, name);
                }
            }
            ENDED => events().ended.push(pid),
            _ => {}
        }
    }
}

/// Finds the program path in a "process started" event. The fields before it
/// differ between Windows versions, but the path always starts the same way.
fn image_path(data: &[u8]) -> Option<String> {
    let prefix: Vec<u8> = r"\Device\".encode_utf16().flat_map(u16::to_le_bytes).collect();
    let start = data.windows(prefix.len()).position(|window| window == prefix)?;
    let units = data[start..].as_chunks::<2>().0.iter().map(|unit| u16::from_le_bytes(*unit));
    Some(char::decode_utf16(units.take_while(|unit| *unit != 0)).map(|c| c.unwrap_or('\u{fffd}')).collect())
}

fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_ne_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

/// Process id and size of a "data sent" or "data received" event. The payload
/// starts with the process id, the size, and both addresses.
fn transfer(id: u16, data: &[u8]) -> Option<(u32, Traffic)> {
    let (address_len, received) = match id {
        10 | 42 => (4, false),  // TCP and UDP over IPv4, sent
        11 | 43 => (4, true),   // TCP and UDP over IPv4, received
        26 | 58 => (16, false), // TCP and UDP over IPv6, sent
        27 | 59 => (16, true),  // TCP and UDP over IPv6, received
        _ => return None,
    };
    let (pid, size) = (u32_at(data, 0)?, u64::from(u32_at(data, 4)?));
    let remote = data.get(8..8 + address_len)?;
    let local = data.get(8 + address_len..8 + 2 * address_len)?;
    let loopback =
        if address_len == 4 { remote[0] == 127 } else { remote[..15] == [0; 15] && remote[15] == 1 };
    if loopback || remote == local {
        return None; // Traffic that never leaves this computer.
    }
    let traffic = if received { Traffic { rx: size, tx: 0 } } else { Traffic { rx: 0, tx: size } };
    Some((pid, traffic))
}

fn process_name(pid: u32) -> String {
    const QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    const SYSTEM: u32 = 4;
    if pid <= SYSTEM {
        return "System".to_owned();
    }
    let mut buffer = [0u16; 1024];
    let mut len = buffer.len() as u32;
    // SAFETY: `len` is the buffer's capacity in characters; the handle is closed.
    let found = unsafe {
        let process = OpenProcess(QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            false
        } else {
            let ok = QueryFullProcessImageNameW(process, 0, buffer.as_mut_ptr(), &mut len);
            CloseHandle(process);
            ok != 0
        }
    };
    let path = found.then(|| String::from_utf16_lossy(&buffer[..(len as usize).min(buffer.len())]));
    path.and_then(|p| names::from_path(&p)).unwrap_or_else(|| "Ended processes".to_owned())
}

/// Hardware address, or the interface index for adapters without one.
type AdapterKey = [u8; 8];

/// Counters of the network adapters that are real hardware. Cloud machines can
/// expose one card twice, under the same hardware address; the larger counter
/// covers both.
fn physical_interfaces() -> HashMap<AdapterKey, Traffic> {
    // Offsets inside MIB_IF_TABLE2 and MIB_IF_ROW2.
    const FIRST_ROW: usize = 8;
    const ROW_SIZE: usize = 1352;
    const INDEX: usize = 8;
    const ADDRESS_LENGTH: usize = 1056;
    const ADDRESS: usize = 1060;
    const FLAGS: usize = 1152;
    const IN_OCTETS: usize = 1208;
    const OUT_OCTETS: usize = 1280;
    const HARDWARE: u8 = 1;
    const FILTER: u8 = 2;

    let mut table: *mut u8 = null_mut();
    // SAFETY: on success the system allocates the table, freed below.
    if unsafe { GetIfTable2(&mut table) } != 0 || table.is_null() {
        return HashMap::new();
    }
    // SAFETY: the table starts with its row count, followed by that many rows.
    let rows = unsafe {
        let count = table.cast::<u32>().read() as usize;
        std::slice::from_raw_parts(table.add(FIRST_ROW), count * ROW_SIZE)
    };
    let number = |row: &[u8], at: usize| {
        let mut bytes = [0u8; 8];
        bytes.copy_from_slice(&row[at..at + 8]);
        u64::from_ne_bytes(bytes)
    };
    let mut found: HashMap<AdapterKey, Traffic> = HashMap::new();
    for row in rows.as_chunks::<ROW_SIZE>().0 {
        // Filter drivers repeat the counters of the adapter below them.
        if row[FLAGS] & (HARDWARE | FILTER) != HARDWARE {
            continue;
        }
        let mut key = AdapterKey::default();
        if row[ADDRESS_LENGTH] == 6 {
            key[..6].copy_from_slice(&row[ADDRESS..ADDRESS + 6]);
        } else {
            key[4..].copy_from_slice(&row[INDEX..INDEX + 4]);
            key[0] = 0xff;
        }
        let now = Traffic { rx: number(row, IN_OCTETS), tx: number(row, OUT_OCTETS) };
        let entry = found.entry(key).or_default();
        *entry = Traffic { rx: entry.rx.max(now.rx), tx: entry.tx.max(now.tx) };
    }
    // SAFETY: allocated by GetIfTable2 and not used afterwards.
    unsafe { FreeMibTable(table) };
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(pid: u32, size: u32, remote: &[u8], local: &[u8]) -> Vec<u8> {
        [&pid.to_ne_bytes(), &size.to_ne_bytes(), remote, local, &[0; 4]].concat()
    }

    #[test]
    fn reads_sent_and_received_events() {
        let v4 = event(42, 1500, &[1, 1, 1, 1], &[10, 0, 0, 2]);
        assert_eq!(transfer(11, &v4), Some((42, Traffic { rx: 1500, tx: 0 })));
        assert_eq!(transfer(42, &v4), Some((42, Traffic { rx: 0, tx: 1500 })));
        let v6 = event(7, 99, &[0x20; 16], &[0xfe; 16]);
        assert_eq!(transfer(59, &v6), Some((7, Traffic { rx: 99, tx: 0 })));
        assert_eq!(transfer(12, &v4), None);
        assert_eq!(transfer(11, &v4[..10]), None);
    }

    #[test]
    fn ignores_loopback_events() {
        assert_eq!(transfer(10, &event(1, 5, &[127, 0, 0, 1], &[127, 0, 0, 1])), None);
        assert_eq!(transfer(10, &event(1, 5, &[10, 0, 0, 2], &[10, 0, 0, 2])), None);
        let mut localhost = [0u8; 16];
        localhost[15] = 1;
        assert_eq!(transfer(26, &event(1, 5, &localhost, &localhost)), None);
    }

    #[test]
    fn finds_the_program_path_at_any_offset() {
        let path = r"\Device\HarddiskVolume3\Windows\System32\curl.exe";
        for before in [28, 41] {
            let mut data = vec![0u8; before];
            data.extend(path.encode_utf16().chain([0, 7]).flat_map(u16::to_le_bytes));
            assert_eq!(image_path(&data).as_deref(), Some(path));
        }
        assert_eq!(image_path(&[0; 64]), None);
    }

    #[test]
    fn resolves_our_own_process_name() {
        assert!(process_name(std::process::id()).starts_with("bytewatch"));
        assert_eq!(process_name(4), "System");
    }

    #[test]
    fn reads_the_interface_table() {
        physical_interfaces();
    }
}
