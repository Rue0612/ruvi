//! Lets a sandbox step back when others want the processor (decision 0137).
//!
//! It keeps nobody safe, so a sandbox starts also when this can't be set.

use std::io::ErrorKind;
use std::thread;
use std::time::Duration;

/// How much the session of this process steps back. With the kernel's
/// `autogroup`, on by default on most desktops, each session gets the same
/// share, and the priority of a process only counts within its session.
/// bubblewrap gives each sandbox a session of its own.
const SESSION: &str = "/proc/self/autogroup";
/// The lowest priority.
const MOST: u8 = 19;
/// The kernel takes one such change every 100 ms, from all users together.
const ATTEMPTS: u32 = 25;
const NEXT_ATTEMPT: Duration = Duration::from_millis(20);

/// Lowers the priority of this process, and of all it starts, by `nice`. It can
/// never raise it.
pub fn step_back(nice: u8) {
    if nice == 0 {
        return;
    }
    // For a kernel without `autogroup`, and for one where a control group
    // shares out the processor. The kernel cuts it at 19.
    let _ = rustix::process::nice(i32::from(nice));
    let session = nice.min(MOST).to_string();
    for _ in 0..ATTEMPTS {
        match std::fs::write(SESSION, &session) {
            Err(err) if err.kind() == ErrorKind::WouldBlock => thread::sleep(NEXT_ATTEMPT),
            _ => return,
        }
    }
}
