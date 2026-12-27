//! What only the inside shows: services at work, and the limits. The rest is
//! in `tests/services_process.rs`, on the real process.

use std::io::{BufRead as _, BufReader};
use std::path::Path;

use super::super::Version;
use super::super::table::Claim;
use super::super::table::tests::access;
use super::*;
use crate::service::tests::needs::{Need, available};

const SHORT: Duration = Duration::from_millis(50);
const LONG: Duration = Duration::from_secs(60);

/// A server in `dir`, and the way to it. `None` where there are no sockets.
fn server(dir: &Path, limits: Limits) -> Option<Server> {
    let listener = available(&[Need::UnixSocket]).then(|| UnixListener::bind(dir.join("s")))?;
    let listener = listener.unwrap();
    listener.set_nonblocking(true).unwrap();
    let (mut paths, _) = user(dir);
    paths.config_dir = "/config".into();
    let (table, woken) = Table::new().unwrap();
    let answers = Arc::new(Answers {
        sites: SiteWatch::start(paths.clone()).unwrap(),
        paths,
        sockets: dir.join("services"),
        program: "/proc/self/exe".into(),
        table,
        limits: limits.work,
    });
    let key = "k".to_owned();
    Some(Server::new(listener, key, answers, woken, limits))
}

fn says(dir: &Path, protocol: u32, version: Version) -> UnixStream {
    let mut stream = UnixStream::connect(dir.join("s")).unwrap();
    let hello = format!(
        "{{\"protocol\":{protocol},\"version\":{version:?},\"key\":\"k\",\"starts\":true,\"config\":\"/config\"}}\n"
    );
    stream.write_all(hello.as_bytes()).unwrap();
    stream
}

fn answer(stream: &UnixStream) -> State {
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line).unwrap();
    serde_json::from_str::<Answer>(&line).unwrap().state
}

/// Lets the server take a connection and hear it. Returns whether it ends.
fn two_steps(server: &mut Server) -> bool {
    server.step().unwrap().is_some() || server.step().unwrap().is_some()
}

/// Why: Rue's rule is that what is at work ends first.
#[test]
fn it_stays_while_a_service_works() {
    let tmp = tempfile::tempdir().unwrap();
    let limits = Limits {
        hello: SHORT,
        first_window: LONG,
        ..Limits::default()
    };
    let Some(mut server) = server(tmp.path(), limits) else {
        return;
    };
    let (key, access) = (("demo".to_owned(), "project".to_owned()), access());
    let table = Arc::clone(&server.answers.table);
    let Claim::Free(slot, _ends) = table.claim(&key, "1", &access).unwrap() else {
        panic!("nobody has it");
    };
    let window = says(tmp.path(), 1, Speaker::this().version);
    assert!(!two_steps(&mut server));
    assert_eq!(answer(&window), State::Ready);

    // The last window closes, and a newer Ruvi of the same protocol comes.
    drop(window);
    assert!(server.step().unwrap().is_none());
    let newer = says(tmp.path(), 1, [99, 0, 0]);
    assert!(!two_steps(&mut server));
    assert_eq!(answer(&newer), State::Ready);
    // One that speaks another protocol can't use it, and doesn't end it.
    let newest = says(tmp.path(), 2, [99, 0, 0]);
    assert!(!two_steps(&mut server));
    assert_eq!(answer(&newest), State::Incompatible);

    drop(newer);
    assert!(server.step().unwrap().is_none());
    assert!(!server.is_done());
    drop(slot);
    // It wakes the process, which has nothing else to wait for.
    while server.step().unwrap().is_none() {}
}

#[test]
fn it_ends_when_no_window_ever_comes() {
    let tmp = tempfile::tempdir().unwrap();
    let limits = Limits {
        hello: LONG,
        first_window: SHORT,
        ..Limits::default()
    };
    let Some(server) = server(tmp.path(), limits) else {
        return;
    };
    let started = Instant::now();
    // Who never says hello is no window.
    let _silent = UnixStream::connect(tmp.path().join("s")).unwrap();
    server.serve().unwrap();
    assert!(started.elapsed() >= SHORT);
}

#[test]
fn it_hangs_up_on_who_says_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let limits = Limits {
        hello: SHORT,
        first_window: LONG,
        ..Limits::default()
    };
    let Some(mut server) = server(tmp.path(), limits) else {
        return;
    };
    let mut silent = UnixStream::connect(tmp.path().join("s")).unwrap();
    // A start is not a hello.
    silent.write_all(b"{").unwrap();
    server.step().unwrap();
    assert_eq!(server.guests.len(), 1);
    while !server.guests.is_empty() {
        server.step().unwrap();
    }
    assert_eq!(silent.read(&mut [0]).unwrap(), 0);
}

/// Why: a program that connects without end must not keep a window out.
#[test]
fn silent_connections_make_room_for_a_window() {
    let tmp = tempfile::tempdir().unwrap();
    let limits = Limits {
        hello: LONG,
        first_window: LONG,
        ..Limits::default()
    };
    let Some(mut server) = server(tmp.path(), limits) else {
        return;
    };
    let connect = || UnixStream::connect(tmp.path().join("s")).unwrap();
    let mut first = connect();
    let _crowd: Vec<_> = (0..MAX_SILENT).map(|_| connect()).collect();
    server.step().unwrap();
    // It hears those before it takes more.
    assert_eq!(server.guests.len(), MAX_ARRIVALS);

    let window = says(tmp.path(), 1, Speaker::this().version);
    while !server.had_window {
        server.step().unwrap();
        let silent = server.guests.iter().filter(|guest| !guest.is_window);
        assert!(silent.count() <= MAX_SILENT);
    }
    assert_eq!(answer(&window), State::Ready);
    assert_eq!(first.read(&mut [0]).unwrap(), 0, "the oldest went first");
}

/// Not a test of its own: the process that the tests of `window.rs` start.
/// The two last arguments are the user's directory and [`super::super::window`]'s mark.
#[test]
fn probe() {
    let args: Vec<String> = std::env::args().collect();
    let [.., dir, mark] = &args[..] else { return };
    if mark != PROBE_MARK {
        return;
    }
    let (paths, runtime) = user(Path::new(dir));
    let code = match run_at(&paths, Some(runtime), Limits::default()) {
        Ok(()) => 0,
        Err(err) => {
            eprintln!("{err}");
            super::super::FAILURE_EXIT
        }
    };
    std::process::exit(code);
}

/// Last argument of [`probe`].
pub(in super::super) const PROBE_MARK: &str = "services-probe";

/// The directories of a user whose home is `dir`, and their runtime directory.
pub(in super::super) fn user(dir: &Path) -> (XdgPaths, std::ffi::OsString) {
    let paths = XdgPaths::from_dirs(dir.join("config"), dir.join("data"), dir.join("state"));
    (paths, dir.join("run").into_os_string())
}
