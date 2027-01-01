use std::fs::File;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use super::{run_until, run_until_with_input, run_with_files_input, run_writer_until};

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

#[test]
fn a_writer_gets_its_input_and_tells_its_errors() {
    let end = Instant::now() + Duration::from_secs(20);
    // More than a pipe holds, both ways.
    let input = vec![b'x'; 1 << 20];
    let script = shell("cat; echo why >&2; exit 3");
    let (status, said) = run_writer_until(script, input.clone(), 1 << 21, end).unwrap();
    assert_eq!(status.code(), Some(3));
    assert_eq!(said, [&*input, b"why\n"].concat());
    // One that never reads it still ends.
    let (status, _) = run_writer_until(shell("exit 0"), input, 10, end).unwrap();
    assert!(status.success());
}

/// Why: a lock that `git` leaves stops every other `git` in the project.
#[test]
fn a_writer_that_takes_too_long_removes_its_lock() {
    let dir = tempfile::tempdir().unwrap();
    let lock = dir.path().join("lock");
    let script = format!(
        "trap \"rm '{0}'; exit 1\" TERM; touch '{0}'; while :; do sleep 0.01; done",
        lock.display()
    );
    let end = Instant::now() + Duration::from_secs(1);
    assert!(run_writer_until(shell(&script), Vec::new(), 10, end).is_err());
    assert!(!lock.exists());

    // One that ignores the request is killed.
    let end = Instant::now() + Duration::from_millis(200);
    let stubborn = shell("trap '' TERM; while :; do sleep 0.01; done");
    assert!(run_writer_until(stubborn, Vec::new(), 10, end).is_err());
    assert!(Instant::now() < end + Duration::from_secs(5));
}

#[test]
fn stdin_helpers_pipe_input_and_keep_stderr_separate() {
    let end = Instant::now() + Duration::from_secs(20);
    let input = b"alpha\0beta\0".to_vec();
    let (status, said) =
        run_until_with_input(shell("cat; echo noise >&2"), input.clone(), 1024, end).unwrap();
    assert!(status.success());
    assert_eq!(said, input);

    let dir = tempfile::tempdir().unwrap();
    let err_path = dir.path().join("errors");
    let err_file = File::create(&err_path).unwrap();
    let (status, said) = run_with_files_input(
        shell("cat; echo oops >&2; exit 2"),
        input.clone(),
        Stdio::from(err_file),
        1024 * 1024,
        1024,
        end,
    )
    .unwrap();
    assert_eq!(status.code(), Some(2));
    assert_eq!(said, input);
    assert_eq!(std::fs::read_to_string(&err_path).unwrap(), "oops\n");
}
