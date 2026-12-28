use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use super::run_until;

/// Whether the process `id` still runs. One that nobody waited for doesn't.
fn runs(id: &str) -> bool {
    let stat = std::fs::read_to_string(Path::new("/proc").join(id).join("stat"));
    stat.is_ok_and(|stat| !stat.contains(") Z "))
}

fn shell(script: &str) -> Command {
    let mut command = Command::new("sh");
    command.args(["-c", script]);
    command
}

/// Why: `git` can be a script that starts the real one.
#[test]
fn what_a_program_started_ends_with_it() {
    for then in ["wait", "exit 0"] {
        let dir = tempfile::tempdir().unwrap();
        let id = dir.path().join("id");
        let script = format!("sleep 60 >&- & echo $! > '{}'; {then}", id.display());
        let end = Instant::now() + Duration::from_secs(3);
        let ended = run_until(shell(&script), 10, end);
        assert_eq!(ended.is_ok(), then == "exit 0", "{then}: {ended:?}");
        let id = std::fs::read_to_string(id).unwrap();
        let limit = Instant::now() + Duration::from_secs(10);
        while runs(id.trim()) {
            assert!(Instant::now() < limit, "{then}: it still runs");
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

/// Why: what is left would keep the answer from ending.
#[test]
fn a_program_left_behind_does_not_hold_the_answer() {
    let end = Instant::now() + Duration::from_secs(20);
    let (status, said) = run_until(shell("sleep 60 & echo x"), 10, end).unwrap();
    assert!(status.success());
    assert_eq!(said, b"x\n");
    assert!(Instant::now() < end);
}

#[test]
fn a_program_has_a_limit_of_memory() {
    let end = Instant::now() + Duration::from_secs(20);
    // The limit comes right after the start. `ulimit` counts in KiB.
    let (_, said) = run_until(shell("sleep 1; ulimit -d"), 100, end).unwrap();
    assert_eq!(said, format!("{}\n", super::MOST_MEMORY / 1024).as_bytes());
}
