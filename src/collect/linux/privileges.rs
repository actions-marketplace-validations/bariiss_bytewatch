//! Keeps file capabilities away from code that does not need them.
//!
//! Capabilities belong to threads. The main thread drops them before it reads
//! any path the user controls (fonts, settings, `XAUTHORITY`), and only the
//! collector thread turns them back on.

use std::ffi::c_ulong;
use std::io;

#[repr(C)]
struct Header {
    version: u32,
    pid: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Sets {
    effective: u32,
    permitted: u32,
    inheritable: u32,
}

unsafe extern "C" {
    fn getauxval(kind: c_ulong) -> c_ulong;
    fn capget(header: *mut Header, data: *mut [Sets; 2]) -> i32;
    fn capset(header: *mut Header, data: *const [Sets; 2]) -> i32;
}

/// Turns capabilities off for this thread and the threads it starts, if the
/// program file granted them. Someone who is already root gains nothing from
/// Bytewatch, and still needs to read their own user's `XAUTHORITY` file.
pub fn lower() -> io::Result<()> {
    const AT_SECURE: c_ulong = 23;
    // SAFETY: plain lookup without pointers.
    if unsafe { getauxval(AT_SECURE) } == 0 {
        return Ok(());
    }
    change(|sets| sets.effective = 0)
}

/// Turns the permitted capabilities back on for this thread.
pub fn raise() -> io::Result<()> {
    change(|sets| sets.effective = sets.permitted)
}

fn change(edit: fn(&mut Sets)) -> io::Result<()> {
    const VERSION_3: u32 = 0x2008_0522;
    const THIS_THREAD: i32 = 0;
    let mut sets = [Sets::default(); 2];
    // SAFETY: version 3 uses exactly two sets; both pointers are valid.
    if unsafe { capget(&mut Header { version: VERSION_3, pid: THIS_THREAD }, &mut sets) } != 0 {
        return Err(io::Error::last_os_error());
    }
    sets.iter_mut().for_each(edit);
    // SAFETY: as above.
    if unsafe { capset(&mut Header { version: VERSION_3, pid: THIS_THREAD }, &sets) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capabilities_can_be_lowered_and_raised() {
        // On its own thread, so other tests keep their capabilities.
        let worker = std::thread::spawn(|| lower().and_then(|()| raise()));
        worker.join().unwrap().unwrap();
    }
}
