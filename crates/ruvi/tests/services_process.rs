//! `ruvi --services`: how it starts, who it listens to and when it ends
//! (decision 0067). The tests speak to the real process over its socket.
#![cfg(target_os = "linux")]

use std::io::{BufRead as _, BufReader, Write as _};
use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use rustix::process::{Pid, getsid};
use tempfile::TempDir;

#[path = "../../test-support/needs.rs"]
mod needs;

use needs::{Need, available};

const RUVI: &str = env!("CARGO_BIN_EXE_ruvi");
const FLAG: &str = "--services";
/// Exit status when it cannot run.
const FAILURE: i32 = 125;
const WAIT_LIMIT: Duration = Duration::from_secs(8);
const TICK: Duration = Duration::from_millis(5);
/// Long enough to see that a process goes on.
const A_WHILE: Duration = Duration::from_millis(200);

/// A user's directories, and the processes a test started for them.
struct User {
    tmp: TempDir,
    started: Vec<Child>,
}

impl User {
    /// `None` where the machine refuses Unix sockets.
    fn new() -> Option<Self> {
        let user = available(&[Need::UnixSocket]).then(|| Self {
            tmp: tempfile::tempdir().unwrap(),
            started: Vec::new(),
        })?;
        std::fs::create_dir(user.runtime()).unwrap();
        Some(user)
    }

    fn config(&self) -> String {
        format!("{}/.config/ruvi", self.tmp.path().display())
    }

    fn runtime(&self) -> PathBuf {
        self.tmp.path().join("run")
    }

    fn command(&self) -> Command {
        let mut command = Command::new(RUVI);
        command
            .arg(FLAG)
            .env_clear()
            .env("HOME", self.tmp.path())
            .env("XDG_RUNTIME_DIR", self.runtime())
            .current_dir(self.tmp.path())
            .stdin(Stdio::null())
            .stderr(Stdio::null());
        command
    }

    fn start(&mut self) -> usize {
        let child = self.command().spawn().unwrap();
        self.started.push(child);
        self.started.len() - 1
    }

    fn socket(&self) -> Option<PathBuf> {
        let entries = std::fs::read_dir(self.runtime().join("ruvi")).ok()?;
        let mut paths = entries.map(|entry| entry.unwrap().path());
        paths.find(|path| path.extension().is_some_and(|end| end == "sock"))
    }

    /// What a window must know to be heard.
    fn key(&self) -> String {
        std::fs::read_to_string(self.socket().unwrap().with_extension("key")).unwrap()
    }

    /// Connects once a process listens.
    fn connect(&self) -> UnixStream {
        let mut stream = None;
        until("a process listens", || {
            stream = self.socket().and_then(|at| UnixStream::connect(at).ok());
            stream.is_some()
        });
        let stream = stream.unwrap();
        stream.set_read_timeout(Some(WAIT_LIMIT)).unwrap();
        stream
    }

    /// Opens a window that says `hello`. Returns it with the answer, empty
    /// when the process hung up.
    fn window(&self, hello: &str) -> (UnixStream, String) {
        let mut stream = self.connect();
        let hello = hello.replace("CONFIG", &self.config());
        let hello = hello.replace("KEY", &self.key());
        let _ = stream.write_all(hello.as_bytes());
        let answer = read_line(&stream);
        (stream, answer)
    }

    fn ended(&mut self, process: usize) -> Option<ExitStatus> {
        self.started[process].try_wait().unwrap()
    }

    fn wait(&mut self, process: usize) -> ExitStatus {
        until("the process ends", || self.ended(process).is_some());
        self.ended(process).unwrap()
    }
}

impl Drop for User {
    fn drop(&mut self) {
        for child in &mut self.started {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn until(what: &str, mut done: impl FnMut() -> bool) {
    let end = Instant::now() + WAIT_LIMIT;
    while !done() {
        assert!(Instant::now() < end, "timed out: {what}");
        std::thread::sleep(TICK);
    }
}

fn read_line(stream: &UnixStream) -> String {
    let mut line = String::new();
    let _ = BufReader::new(stream).read_line(&mut line);
    line
}

fn version() -> [u64; 3] {
    let mut parts = env!("CARGO_PKG_VERSION").split(['.', '-']);
    [(); 3].map(|()| parts.next().unwrap().parse().unwrap())
}

/// A hello. [`User::window`] puts the key and the config directory in it.
fn hello(protocol: u32, version: [u64; 3]) -> String {
    format!(
        "{{\"protocol\":{protocol},\"version\":{version:?},\"key\":\"KEY\",\"starts\":true,\"config\":\"CONFIG\"}}\n"
    )
}

/// What a window of this Ruvi says.
fn hi() -> String {
    hello(1, version())
}

fn mode(path: &Path) -> u32 {
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[test]
fn it_ends_when_the_last_window_closes() {
    let Some(mut user) = User::new() else { return };
    let process = user.start();
    let (first, answer) = user.window(&hi());
    assert!(answer.contains(r#""state":"ready""#), "{answer}");
    let (second, answer) = user.window(&hi());
    assert!(answer.contains(r#""state":"ready""#), "{answer}");

    drop(first);
    std::thread::sleep(A_WHILE);
    assert_eq!(user.ended(process), None);
    drop(second);
    assert!(user.wait(process).success());
}

#[test]
fn several_started_at_once_leave_one() {
    let Some(mut user) = User::new() else { return };
    let all: Vec<usize> = (0..6).map(|_| user.start()).collect();
    let (_window, answer) = user.window(&hi());
    assert!(answer.contains(r#""state":"ready""#), "{answer}");
    let mut running = all.clone();
    until("the others end", || {
        running.retain(|process| {
            let ended = user.ended(*process);
            // Not a failure: the work is in good hands.
            assert!(ended.is_none_or(|status| status.success()), "{ended:?}");
            ended.is_none()
        });
        running.len() == 1
    });
    std::thread::sleep(A_WHILE);
    assert_eq!(user.ended(running[0]), None);
}

#[test]
fn another_one_takes_over_after_a_crash() {
    let Some(mut user) = User::new() else { return };
    let crashed = user.start();
    let (window, _) = user.window(&hi());
    user.started[crashed].kill().unwrap();
    user.wait(crashed);
    assert_eq!(read_line(&window), "", "its windows see that it is gone");

    let process = user.start();
    let (_window, answer) = user.window(&hi());
    assert!(answer.contains(r#""state":"ready""#), "{answer}");
    assert_eq!(user.ended(process), None);
}

/// Why: after an update, the program that runs should be the new one as soon
/// as nothing is lost by it.
#[test]
fn it_gives_way_to_a_newer_ruvi() {
    let Some(mut user) = User::new() else { return };
    let [major, minor, patch] = version();
    let process = user.start();
    let (_old, _) = user.window(&hi());
    let (older, answer) = user.window(&hello(1, [0, 0, 1]));
    assert!(answer.contains(r#""state":"ready""#), "{answer}");
    drop(older);

    let (new, answer) = user.window(&hello(1, [major, minor, patch + 1]));
    assert!(answer.contains(r#""state":"retiring""#), "{answer}");
    assert!(user.wait(process).success());
    assert_eq!(read_line(&new), "");
}

/// Why: windows of two versions that take turns must not end each other's
/// process for ever.
#[test]
fn it_never_gives_way_to_an_older_ruvi() {
    let Some(mut user) = User::new() else { return };
    let process = user.start();
    let (_window, _) = user.window(&hi());
    let (_other, answer) = user.window(&hello(0, version()));
    assert!(answer.contains(r#""state":"incompatible""#), "{answer}");
    std::thread::sleep(A_WHILE);
    assert_eq!(user.ended(process), None);

    // It learns only the protocol and the version of a newer one.
    let (_newer, answer) = user.window(
        "{\"protocol\":2,\"version\":[99,0,0],\"key\":\"KEY\",\"starts\":true,\"new\":[]}\n",
    );
    assert!(answer.contains(r#""state":"retiring""#), "{answer}");
}

/// Why: what it doesn't understand must neither do anything nor keep it alive.
#[test]
fn it_hangs_up_on_anything_else() {
    let Some(mut user) = User::new() else { return };
    let process = user.start();
    let (window, _) = user.window(&hi());
    let long = "x".repeat(1024 * 1024);
    let more = format!("{}{{\"method\":\"run\"}}\n", hi());
    for said in [
        "\n",
        "hello\n",
        "{}\n",
        &long,
        &more,
        &hi().replace("CONFIG", "relative"),
        &hi().replace("config", "other"),
    ] {
        let start: String = said.chars().take(40).collect();
        assert_eq!(user.window(said).1, "", "{start}");
    }
    // A window that says more than its hello loses its place too.
    let (mut chatty, answer) = user.window(&hi());
    assert!(answer.contains("ready"), "{answer}");
    chatty.write_all(b"more\n").unwrap();
    assert_eq!(read_line(&chatty), "");

    assert_eq!(user.ended(process), None);
    let _silent = user.connect();
    drop(window);
    assert!(user.wait(process).success(), "a silent guest is no window");
}

/// Why: `config.toml` says what plugins may do, so the process must not use
/// one that the window doesn't have.
#[test]
fn it_refuses_a_window_with_another_config() {
    let Some(mut user) = User::new() else { return };
    let process = user.start();
    let (_window, answer) = user.window(&hi());
    assert!(!answer.contains("config"), "{answer}");
    let (_other, answer) = user.window(&hi().replace("CONFIG", "/other"));
    assert!(answer.contains(r#""state":"otherconfig""#), "{answer}");
    assert!(answer.contains(&user.config()), "{answer}");
    assert_eq!(user.ended(process), None);
}

/// Why: a window that only joins would leave everybody without a process.
#[test]
fn it_gives_way_only_to_a_window_that_starts_another() {
    let Some(mut user) = User::new() else { return };
    let process = user.start();
    let (_window, _) = user.window(&hi());
    let joins = hello(1, [99, 0, 0]).replace("true", "false");
    let (_newer, answer) = user.window(&joins);
    assert!(answer.contains("ready"), "{answer}");
    let (_newest, answer) = user.window(&joins.replace("\"protocol\":1", "\"protocol\":2"));
    assert!(answer.contains("incompatible"), "{answer}");
    // Nor to one that couldn't share it with these windows.
    let (_other, answer) = user.window(&hello(1, [99, 0, 0]).replace("CONFIG", "/other"));
    assert!(answer.contains("otherconfig"), "{answer}");
    assert_eq!(user.ended(process), None);
}

/// Why: without bubblewrap a plugin can connect to any socket of the user, and
/// can guess the name of this one. It can't read the key beside it.
#[test]
fn a_program_without_the_key_is_not_heard() {
    let Some(mut user) = User::new() else { return };
    let process = user.start();
    let (_window, _) = user.window(&hi());
    for key in ["", "0", &"0".repeat(64)] {
        for hello in [hi(), hello(1, [99, 0, 0]), hello(2, [99, 0, 0])] {
            let (_stream, answer) = user.window(&hello.replace("KEY", key));
            assert_eq!(answer, "", "{key}");
        }
    }
    assert_eq!(user.ended(process), None);

    let key = user.socket().unwrap().with_extension("key");
    assert_eq!(mode(&key), 0o600);
    assert!(user.key().len() >= 64);
    let output = Command::new(RUVI)
        .args(["--sandbox-exec", "--require-landlock"])
        .args([
            "--read", "/usr", "--read", "/lib", "--read", "/lib64", "--read", "/etc",
        ])
        .args([
            "--execute",
            "/usr",
            "--execute",
            "/lib",
            "--execute",
            "/lib64",
        ])
        .args(["--", "/usr/bin/cat"])
        .arg(&key)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&output.stderr);
    if said.contains("Landlock") && std::env::var_os("GITHUB_ACTIONS").is_none() {
        eprintln!("skipping the sandbox: {said}");
        return;
    }
    assert!(said.contains("Permission denied"), "{said}");
    assert_eq!(output.stdout, b"");
}

/// Why: another start gets a new key, so one that leaked is worth nothing.
#[test]
fn each_process_has_its_own_key() {
    let Some(mut user) = User::new() else { return };
    let first = user.start();
    let (window, _) = user.window(&hi());
    let key = user.key();
    drop(window);
    user.wait(first);
    user.start();
    until("another key", || user.key() != key);
}

/// Why: a full disk must not end a process that has work.
#[test]
fn it_runs_when_its_log_cannot_be_written() {
    let Some(mut user) = User::new() else { return };
    let full = std::fs::File::options().write(true).open("/dev/full");
    let child = user.command().stderr(full.unwrap()).spawn().unwrap();
    user.started.push(child);
    let (_window, answer) = user.window(&hi());
    assert!(answer.contains("ready"), "{answer}");
}

#[test]
fn it_is_private_and_leaves_the_terminal_and_the_project() {
    let Some(mut user) = User::new() else { return };
    let process = user.start();
    let _window = user.window(&hi());
    let socket = user.socket().unwrap();
    assert_eq!(mode(&socket), 0o600);
    assert_eq!(mode(socket.parent().unwrap()), 0o700);

    let id = user.started[process].id();
    let pid = Pid::from_raw(i32::try_from(id).unwrap());
    assert_eq!(Some(getsid(pid).unwrap()), pid);
    if available(&[Need::OtherProcesses]) {
        let of = |name: &str| PathBuf::from(format!("/proc/{id}/{name}"));
        assert_eq!(std::fs::read_link(of("cwd")).unwrap(), Path::new("/"));
        let name = std::fs::read_to_string(of("comm")).unwrap();
        assert_eq!(name, "ruvi-services\n");
    }
}

/// Why: a socket in a place where others can write can be swapped for theirs.
#[test]
fn it_refuses_a_place_others_can_write() {
    let Some(user) = User::new() else { return };
    let place = user.runtime().join("ruvi");
    std::fs::create_dir(&place).unwrap();
    std::fs::set_permissions(&place, std::fs::Permissions::from_mode(0o777)).unwrap();
    let output = user.command().stderr(Stdio::piped()).output().unwrap();
    assert_eq!(output.status.code(), Some(FAILURE));
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(said.contains("others can write"), "{said}");
}

/// Why: `ruvi *` in a hostile project can put file names here.
#[test]
fn it_takes_no_arguments() {
    let Some(user) = User::new() else { return };
    let output = user.command().arg("x.sh").output().unwrap();
    assert_eq!(output.status.code(), Some(FAILURE));
    assert_eq!(user.socket(), None);
}
