//! No program in a sandbox that a service asked for (decision 0068) gets a file
//! that Ruvi has open. The only test of its file, because other tests of the
//! same process would open files too while it looks.
#![cfg(target_os = "linux")]

#[expect(
    clippy::allow_attributes,
    reason = "the sandbox tests share helpers, and #[expect(dead_code)] is unfulfilled in some"
)]
#[allow(dead_code, reason = "each test binary uses part of the helpers")]
mod service_sandbox_support;

#[path = "../../test-support/needs.rs"]
mod needs;

use std::collections::BTreeSet;

use needs::Need;
use service_sandbox_support::Service;

/// The flag of a file that no started program gets (`O_CLOEXEC`), as in
/// `/proc/self/fdinfo`.
const CLOSE_ON_EXEC: u32 = 0o2_000_000;

const SERVICES: usize = 8;
/// Sandboxes of each, one after the other.
const SANDBOXES: usize = 10;

/// What this process hands to every program it starts, by number: what it got
/// itself from whoever started it. GitHub's runner leaves some files open.
fn inherited() -> BTreeSet<u32> {
    let entries = std::fs::read_dir("/proc/self/fdinfo").expect("fdinfo");
    let stays_open = |number: u32| {
        // The one that lists the folder is gone by now.
        let info = std::fs::read_to_string(format!("/proc/self/fdinfo/{number}")).ok()?;
        let flags = info.lines().find_map(|line| line.strip_prefix("flags:"))?;
        let flags = u32::from_str_radix(flags.trim(), 8).expect("octal");
        (flags & CLOSE_ON_EXEC == 0).then_some(number)
    };
    let numbers = entries.map(|entry| entry.expect("entry").file_name());
    let numbers = numbers.map(|name| name.to_str().expect("text").parse().expect("number"));
    numbers.filter_map(stays_open).chain(0..=2).collect()
}

/// Several services at once, each with a thread that starts its sandboxes, so
/// that one could get what is open for another.
#[test]
fn a_program_gets_no_open_file_but_its_own() {
    if !needs::available(&[Need::NestedSandbox, Need::UnixSocket]) {
        return;
    }
    let from_outside = inherited();
    let services: Option<Vec<_>> = (0..SERVICES).map(|_| Service::new()).collect();
    let Some(services) = services else {
        return;
    };
    std::thread::scope(|scope| {
        for service in &services {
            scope.spawn(|| {
                for _ in 0..SANDBOXES {
                    let open = service.sh("cd /proc/self/fd && echo *", |r| {
                        r.read.push("/proc/self".into());
                        r.read.push(service.at("project"));
                    });
                    let open = open.split_whitespace().map(|n| n.parse().unwrap());
                    let open: BTreeSet<u32> = open.collect();
                    let own = open.difference(&from_outside).count();
                    assert_eq!(own, 1, "only the folder being listed: {open:?}");
                }
            });
        }
    });
}
