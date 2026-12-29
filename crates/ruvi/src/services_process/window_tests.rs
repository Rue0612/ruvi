//! A window finds, starts and keeps the process, which is this test binary
//! run again (`server::tests::probe`).

use std::os::unix::net::UnixListener;
use std::path::Path;

use rustix::process::{Pid, Signal, kill_process};
use tempfile::TempDir;

use super::super::server::tests::{PROBE_MARK, user};
use super::*;
use crate::service::tests::needs::{Need, available};

const WAIT_LIMIT: Duration = Duration::from_secs(8);
const TICK: Duration = Duration::from_millis(5);

/// A user without any process yet. `None` where the machine refuses sockets.
fn new_user() -> Option<TempDir> {
    let tmp = available(&[Need::UnixSocket]).then(|| tempfile::tempdir().unwrap())?;
    ruvi_core::persistence::create_private_dir(&tmp.path().join("run")).unwrap();
    Some(tmp)
}

pub(crate) fn window(home: &Path) -> ServicesProcess {
    let (paths, runtime) = user(home);
    let probe = std::env::current_exe().unwrap();
    let args = [
        "services_process::server::tests::probe",
        "--exact",
        "--nocapture",
    ];
    let mut launcher = vec![probe.into_os_string()];
    launcher.extend(args.map(OsString::from));
    launcher.extend([home.as_os_str().to_owned(), PROBE_MARK.into()]);
    ServicesProcess {
        runtime: Some(runtime),
        launcher,
        limit: WAIT_LIMIT,
        ..ServicesProcess::new(paths)
    }
}

pub(crate) fn paths(home: &Path) -> XdgPaths {
    user(home).0
}

/// A window that soon gives up.
pub(crate) fn impatient_window(home: &Path) -> ServicesProcess {
    ServicesProcess {
        limit: START_EVERY,
        ..window(home)
    }
}

/// Makes the user's process look as if it ran, but it never listens.
pub(crate) fn lock(home: &Path) -> std::fs::File {
    // A program that another test starts has the file of an earlier lock open
    // for a moment.
    let mut lock = None;
    until("no process runs", || {
        lock = place(home).lock().unwrap();
        lock.is_some()
    });
    lock.unwrap()
}

/// A process that says the same to every request, and keeps what it was asked.
pub(crate) fn stand_in(home: &Path, reply: &'static str) -> std::sync::mpsc::Receiver<String> {
    let place = place(home);
    std::fs::write(&place.key, "k").unwrap();
    let listener = UnixListener::bind(&place.socket).unwrap();
    let (tell, asked) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let tell = tell.clone();
            std::thread::spawn(move || {
                let mut stream = BufReader::new(stream.unwrap());
                let mut line = String::new();
                stream.read_line(&mut line).unwrap();
                let [major, minor, patch] = Speaker::this().version;
                let ready = format!(
                    "{{\"protocol\":1,\"version\":[{major},{minor},{patch}],\"state\":\"ready\"}}"
                );
                writeln!(stream.get_mut(), "{ready}").unwrap();
                line.clear();
                // A window that only stays says no more.
                if stream.read_line(&mut line).is_ok_and(|len| len > 0) {
                    let _ = tell.send(line);
                    let _ = writeln!(stream.get_mut(), "{reply}");
                }
            });
        }
    });
    asked
}

/// Makes room for another [`stand_in`].
pub(crate) fn forget_stand_in(home: &Path) {
    std::fs::remove_file(place(home).socket).unwrap();
}

/// A window whose process can't start.
pub(crate) fn broken_window(home: &Path) -> ServicesProcess {
    let script = "echo cannot do it >&2; exit 125";
    ServicesProcess {
        launcher: ["/bin/sh", "-c", script].map(OsString::from).into(),
        ..window(home)
    }
}

fn place(home: &Path) -> Place {
    let (paths, runtime) = user(home);
    Place::find(&paths, Some(runtime)).unwrap()
}

/// The process, as its log names it.
fn process(home: &Path) -> Pid {
    let log = std::fs::read_to_string(place(home).log).unwrap();
    let number = log.lines().next().unwrap().rsplit(' ').next().unwrap();
    Pid::from_raw(number.parse().unwrap()).unwrap()
}

/// Whether a process holds the lock.
pub(crate) fn runs(home: &Path) -> bool {
    place(home).lock().unwrap().is_none()
}

fn until(what: &str, mut done: impl FnMut() -> bool) {
    let end = Instant::now() + WAIT_LIMIT;
    while !done() {
        assert!(Instant::now() < end, "timed out: {what}");
        std::thread::sleep(TICK);
    }
}

pub(crate) fn is_connected(window: &ServicesProcess) -> bool {
    let connection = window.connection.lock().unwrap();
    connection
        .as_ref()
        .is_some_and(|open| is_open(&open.stream))
}

/// Why: a user with no service must not get a process for nothing.
#[test]
fn joining_never_starts_the_process() {
    let Some(home) = new_user() else { return };
    let window = window(home.path());
    window.join();
    assert!(!is_connected(&window));
    assert!(!runs(home.path()));
    assert!(!place(home.path()).log.exists());
}

#[test]
fn windows_share_one_process_until_the_last_closes() {
    let Some(home) = new_user() else { return };
    let first = window(home.path());
    first.start().unwrap();
    let started = process(home.path());
    first.start().unwrap();
    let second = window(home.path());
    second.join();
    assert!(is_connected(&second));
    assert_eq!(process(home.path()), started);

    drop(first);
    std::thread::sleep(TICK * 20);
    assert!(is_connected(&second));
    drop(second);
    until("it ends", || !runs(home.path()));
}

#[test]
fn windows_that_start_it_at_once_get_one() {
    let Some(home) = new_user() else { return };
    let windows: Vec<_> = (0..4).map(|_| window(home.path())).collect();
    std::thread::scope(|scope| {
        for window in &windows {
            scope.spawn(|| window.start().unwrap());
        }
    });
    let pids = windows.iter().map(|window| {
        let connection = window.connection.lock().unwrap();
        let stream = &connection.as_ref().unwrap().stream;
        rustix::net::sockopt::socket_peercred(stream).unwrap().pid
    });
    let pids: std::collections::BTreeSet<_> = pids.map(Pid::as_raw_nonzero).collect();
    assert_eq!(pids.len(), 1);
    assert!(windows.iter().all(is_connected));
}

#[test]
fn a_window_starts_it_again_after_a_crash() {
    let Some(home) = new_user() else { return };
    let window = window(home.path());
    window.start().unwrap();
    let crashed = process(home.path());
    kill_process(crashed, Signal::KILL).unwrap();
    until("the window sees it", || !is_connected(&window));
    window.start().unwrap();
    assert!(is_connected(&window));
    assert_ne!(process(home.path()), crashed);
}

/// Why: a process lives longer than its window, and must not keep the user's
/// secrets.
#[test]
fn it_gets_the_short_environment() {
    let Some(home) = new_user() else { return };
    if !available(&[Need::OtherProcesses]) {
        return;
    }
    let window = window(home.path());
    window.start().unwrap();
    let pid = process(home.path()).as_raw_nonzero();
    let environment = std::fs::read(format!("/proc/{pid}/environ")).unwrap();
    let environment = String::from_utf8_lossy(&environment);
    assert!(environment.contains("PATH="), "{environment}");
    assert!(!environment.contains("CARGO_MANIFEST_DIR"), "{environment}");
}

#[test]
fn a_start_that_fails_is_explained() {
    let Some(home) = new_user() else { return };
    let said = broken_window(home.path()).start().unwrap_err();
    assert!(
        said.starts_with("it could not start: cannot do it (log: "),
        "{said}"
    );
}

/// Why: "it did not answer" would say nothing about what to do.
#[test]
fn a_process_out_of_reach_is_explained() {
    let Some(home) = new_user() else { return };
    let first = window(home.path());
    first.start().unwrap();
    let elsewhere = home.path().join("elsewhere");
    std::fs::create_dir(&elsewhere).unwrap();
    // What it starts finds the lock taken.
    let other = ServicesProcess {
        runtime: Some(elsewhere.into_os_string()),
        limit: START_EVERY * 5,
        ..window(home.path())
    };
    assert_eq!(other.start().unwrap_err(), OUT_OF_REACH);
    assert!(is_connected(&first));
}

/// Why: a window can join an older process while that one has work, and later
/// it has none.
#[test]
fn an_older_process_is_asked_again_to_give_way() {
    let Some(home) = new_user() else { return };
    let window = window(home.path());
    window.start().unwrap();
    let version = || {
        let connection = window.connection.lock().unwrap();
        connection.as_ref().unwrap().process.version
    };
    window
        .connection
        .lock()
        .unwrap()
        .as_mut()
        .unwrap()
        .process
        .version = [0, 0, 0];
    window.join();
    assert_eq!(version(), [0, 0, 0], "joining changes nothing");
    window.start().unwrap();
    assert_eq!(version(), Speaker::this().version);
}

/// Why: the process can be stopped, or its queue full, and the next
/// `service/start` of the window would wait for this one.
#[test]
fn a_process_that_never_answers_is_given_up() {
    let Some(home) = new_user() else { return };
    let place = place(home.path());
    std::fs::write(&place.key, "k").unwrap();
    let _listener = UnixListener::bind(&place.socket).unwrap();
    let window = ServicesProcess {
        limit: START_EVERY,
        ..window(home.path())
    };
    let started = Instant::now();
    let said = window.start().unwrap_err();
    assert!(said.starts_with("it did not answer"), "{said}");
    assert!(started.elapsed() < WAIT_LIMIT);
}

/// A process that answers every hello with `state`, and then hangs up.
fn answers(home: &Path, state: &'static str, times: usize) -> std::thread::JoinHandle<()> {
    let place = place(home);
    std::fs::write(&place.key, "k").unwrap();
    let listener = UnixListener::bind(&place.socket).unwrap();
    std::thread::spawn(move || {
        for _ in 0..times {
            let (mut stream, _) = listener.accept().unwrap();
            let mut hello = String::new();
            BufReader::new(&stream).read_line(&mut hello).unwrap();
            let answer = format!("{{\"protocol\":9,\"version\":[9,8,7],\"state\":\"{state}\"}}\n");
            stream.write_all(answer.as_bytes()).unwrap();
        }
    })
}

#[test]
fn another_version_at_work_is_named() {
    let Some(home) = new_user() else { return };
    let other = answers(home.path(), "incompatible", 1);
    let said = window(home.path()).start().unwrap_err();
    assert!(said.starts_with("ruvi 9.8.7 still runs"), "{said}");
    other.join().unwrap();
}

#[test]
fn a_process_with_another_config_is_named() {
    let Some(home) = new_user() else { return };
    let first = window(home.path());
    first.start().unwrap();
    let mut other = window(home.path());
    other.paths.config_dir = "/other".into();
    let said = other.start().unwrap_err();
    let config = home.path().join("config");
    assert!(said.contains(&config.display().to_string()), "{said}");
    assert!(said.contains("/other"), "{said}");
}

/// Why: an older process that gives way leaves its socket behind.
#[test]
fn a_window_takes_the_place_of_one_that_gives_way() {
    let Some(home) = new_user() else { return };
    let older = answers(home.path(), "retiring", 1);
    let window = window(home.path());
    window.start().unwrap();
    older.join().unwrap();
    assert!(is_connected(&window));
    assert!(runs(home.path()));
}
