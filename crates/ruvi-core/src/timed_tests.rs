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
    let dir = tempfile::tempdir().unwrap();
    let id = dir.path().join("id");
    let script = format!("sleep 60 & echo $! > '{}'; wait", id.display());
    let end = Instant::now() + Duration::from_secs(1);
    assert!(run_until(shell(&script), 10, end).is_err());
    let id = std::fs::read_to_string(id).unwrap();
    let limit = Instant::now() + Duration::from_secs(10);
    while runs(id.trim()) {
        assert!(Instant::now() < limit, "it still runs");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_program_left_behind_does_not_hold_the_answer() {
    let started = Instant::now();
    let end = started + Duration::from_secs(1);
    assert!(run_until(shell("sleep 30 & echo x"), 10, end).is_err());
    assert!(started.elapsed() < Duration::from_secs(20));
}

#[test]
fn a_program_can_not_fill_the_memory() {
    let end = Instant::now() + Duration::from_secs(20);
    let endless = shell("exec tail -c 3000000000 /dev/zero");
    let (status, _) = run_until(endless, 1, end).unwrap();
    assert!(!status.success());
}
