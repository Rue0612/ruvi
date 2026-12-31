use std::fs::OpenOptions;
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rustix::fs::OFlags;
use rustix::io::Errno;

use super::*;

const TEST_MAX_PRINTED: usize = 1024 * 1024;

fn run_with_interrupt(
    command: &str,
    input: Option<&str>,
    ctrl_c_once: Option<&Path>,
) -> Result<ProgramOutput, String> {
    run_command(
        Path::new("/bin/sh"),
        TEST_MAX_PRINTED,
        command,
        input.map(str::to_owned),
        || ctrl_c_once.is_some_and(Path::exists),
    )
}

fn run(command: &str, input: Option<&str>) -> (String, ProgramEnd) {
    let output = run_with_interrupt(command, input, None).unwrap();
    (String::from_utf8(output.printed).unwrap(), output.ended)
}

/// Longer than a test takes, shorter than a program would run by itself.
const SOON: Duration = Duration::from_secs(5);

/// More than can wait between a program and Ruvi, in the pipe and in the chunks
/// read ahead. Once a program printed as much, Ruvi has what came before it.
const MORE_THAN_WAITS: usize = 4 * CHUNKS_AHEAD * CHUNK_BYTES;

fn ended_soon(since: Instant) {
    assert!(since.elapsed() < SOON, "took {:?}", since.elapsed());
}

/// Fails unless every program that has the named pipe `held` open goes away:
/// the system ends them a moment after they are told to. The pipe tells it
/// also where a sandbox hides other processes.
fn assert_let_go(held: &Path) {
    let start = Instant::now();
    while is_held(held) {
        assert!(start.elapsed() < SOON, "a program still runs");
        thread::sleep(CHECK);
    }
}

/// Whether a program has the named pipe open to read: without one, the system
/// refuses to open it to write.
fn is_held(pipe: &Path) -> bool {
    let nonblock = i32::try_from(OFlags::NONBLOCK.bits()).unwrap();
    let opened = OpenOptions::new()
        .write(true)
        .custom_flags(nonblock)
        .open(pipe);
    match opened {
        Ok(_) => true,
        Err(err) if err.raw_os_error() == Some(Errno::NXIO.raw_os_error()) => false,
        Err(err) => panic!("{}: {err}", pipe.display()),
    }
}

#[test]
fn output_and_errors_come_in_order_with_the_exit_code() {
    let printed = run("echo a; echo b >&2; echo c; exit 3", None);
    assert_eq!(printed, ("a\nb\nc\n".to_owned(), ProgramEnd::Code(3)));
    assert_eq!(run("kill -9 $$", None).1, ProgramEnd::Killed);
}

#[test]
fn a_program_left_behind_goes_on_without_being_waited_for() {
    let start = Instant::now();
    let dir = tempfile::tempdir().unwrap();
    let (go, done) = (dir.path().join("go"), dir.path().join("done"));
    // It also ends when the test fails, which removes the folder.
    let command = format!(
        "while [ -d {} ] && [ ! -e {} ]; do sleep 0.02; done && echo > {} &",
        dir.path().display(),
        go.display(),
        done.display()
    );
    let (printed, ended) = run(&command, None);
    ended_soon(start);
    assert_eq!((printed.as_str(), ended), ("", ProgramEnd::Code(0)));
    let start = Instant::now();
    std::fs::write(&go, "").unwrap();
    while !done.exists() {
        assert!(start.elapsed() < SOON, "it did not go on");
        thread::sleep(CHECK);
    }
}

#[test]
fn it_reads_its_input_and_nothing_without_one() {
    let long = "a line\n".repeat(100_000);
    assert_eq!(run("cat", Some(&long)), (long.clone(), ProgramEnd::Code(0)));
    assert_eq!(run("head -n 1", Some(&long)).0, "a line\n");
    assert_eq!(run("true", Some(&long)).1, ProgramEnd::Code(0));
    assert_eq!(run("cat", None), (String::new(), ProgramEnd::Code(0)));
}

#[test]
fn ctrl_c_ends_it_with_what_it_started_and_keeps_what_it_printed() {
    let start = Instant::now();
    let dir = tempfile::tempdir().unwrap();
    let (ready, held) = (dir.path().join("ready"), dir.path().join("held"));
    let command = format!(
        "mkfifo {0} && exec 3<>{0}; trap '' INT; sleep 1000 & \
         echo printed; head -c {MORE_THAN_WAITS} /dev/zero; echo > {1}; wait; sleep 1000",
        held.display(),
        ready.display()
    );
    let output = run_command(
        Path::new("/bin/sh"),
        2 * MORE_THAN_WAITS,
        &command,
        None,
        || ready.exists(),
    )
    .unwrap();
    ended_soon(start);
    assert_eq!(output.ended, ProgramEnd::Stopped);
    assert!(output.printed.starts_with(b"printed\n"));
    assert_let_go(&held);
}

#[test]
fn ctrl_c_also_ends_one_that_closed_its_output() {
    let start = Instant::now();
    let dir = tempfile::tempdir().unwrap();
    let ready = dir.path().join("ready");
    let command = format!("exec >{} 2>&1; sleep 1000", ready.display());
    let output = run_with_interrupt(&command, None, Some(&ready)).unwrap();
    ended_soon(start);
    assert_eq!(output.ended, ProgramEnd::Stopped);
}

#[test]
fn it_can_clean_up_after_ctrl_c() {
    let dir = tempfile::tempdir().unwrap();
    let (ready, done) = (dir.path().join("ready"), dir.path().join("done"));
    let command = format!(
        "trap 'echo > {}; exit' INT; echo > {}; sleep 1000",
        done.display(),
        ready.display()
    );
    run_with_interrupt(&command, None, Some(&ready)).unwrap();
    assert!(done.exists());
}

#[test]
fn endless_output_is_stopped_at_the_limit() {
    let start = Instant::now();
    let output = run_with_interrupt("yes", None, None).unwrap();
    ended_soon(start);
    assert_eq!(output.ended, ProgramEnd::TooMuch);
    assert_eq!(output.printed.len(), TEST_MAX_PRINTED);
}

#[test]
fn one_that_waits_for_the_keyboard_is_ended() {
    let start = Instant::now();
    let (printed, ended) = run("echo before; kill -TTIN $$; echo after", None);
    ended_soon(start);
    assert_eq!(
        (printed.as_str(), ended),
        ("before\n", ProgramEnd::WantedKeyboard)
    );
}

#[test]
fn a_missing_shell_is_told() {
    let told = run_command(
        Path::new("/nowhere/sh"),
        TEST_MAX_PRINTED,
        "ls",
        None,
        || false,
    )
    .unwrap_err();
    assert!(told.contains("/nowhere/sh"), "{told}");
}

#[test]
fn the_shell_is_a_full_path() {
    let path = |named: &str| super::super::shell_path(Some(named.into()));
    assert_eq!(path("/usr/bin/fish"), PathBuf::from("/usr/bin/fish"));
    assert_eq!(path("./sh"), PathBuf::from("/bin/sh"));
    assert_eq!(path(""), PathBuf::from("/bin/sh"));
    assert_eq!(super::super::shell_path(None), PathBuf::from("/bin/sh"));
}

#[test]
fn spawn_runs_on_a_worker_thread_and_stops_on_cancel_flag() {
    let start = Instant::now();
    let dir = tempfile::tempdir().unwrap();
    let ready = dir.path().join("ready");
    let cancel = Arc::new(AtomicBool::new(false));
    let (tx, rx) = std::sync::mpsc::channel();
    let command = format!("echo > {}; sleep 1000", ready.display());
    let shell = Shell {
        path: PathBuf::from("/bin/sh"),
        max_printed: TEST_MAX_PRINTED,
    };
    shell
        .spawn(command, None, Arc::clone(&cancel), move |res| {
            let _ = tx.send(res);
        })
        .unwrap();
    while !ready.exists() {
        assert!(start.elapsed() < SOON, "worker never started");
        thread::sleep(CHECK);
    }
    cancel.store(true, Ordering::SeqCst);
    let output = rx.recv_timeout(SOON).unwrap().unwrap();
    ended_soon(start);
    assert_eq!(output.ended, ProgramEnd::Stopped);
}

#[test]
fn fit_status_shows_running_hint_and_truncates_long_commands() {
    let short = super::super::fit_status("Running !", "sleep 10", " (Ctrl-C to stop)", 80);
    assert_eq!(short, "Running !sleep 10 (Ctrl-C to stop)");

    let long = "a".repeat(80);
    let fitted = super::super::fit_status("Running !", &long, " (Ctrl-C to stop)", 40);
    assert_eq!(fitted.chars().count(), 40);
    assert!(fitted.starts_with("Running !"));
    assert!(fitted.ends_with("… (Ctrl-C to stop)"));
}
