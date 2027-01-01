//! A user with a real `ruvi --services`, spoken to over its socket.

pub mod service;
pub mod talk;

use std::io::{BufRead as _, BufReader, ErrorKind, Write as _};
use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use ruvi_core::persistence::create_private_dir;
use tempfile::TempDir;

use crate::needs::{Need, available};

pub const RUVI: &str = env!("CARGO_BIN_EXE_ruvi");
const FLAG: &str = "--services";
pub const WAIT_LIMIT: Duration = Duration::from_secs(15);
const TICK: Duration = Duration::from_millis(5);

/// A user's directories, and the processes a test started for them.
pub struct User {
    pub tmp: TempDir,
    pub started: Vec<Child>,
    /// The Ruvi that runs.
    pub program: PathBuf,
}

impl User {
    /// `None` where the machine refuses Unix sockets.
    pub fn new() -> Option<Self> {
        let user = available(&[Need::UnixSocket]).then(|| Self {
            // A random name had "KEY" in it once: see `window`.
            tmp: tempfile::Builder::new().prefix(".KEY").tempdir().unwrap(),
            started: Vec::new(),
            program: RUVI.into(),
        })?;
        create_private_dir(&user.runtime()).unwrap();
        Some(user)
    }

    pub fn config(&self) -> String {
        format!("{}/.config/ruvi", self.tmp.path().display())
    }

    pub fn runtime(&self) -> PathBuf {
        self.tmp.path().join("run")
    }

    pub fn command(&self) -> Command {
        let mut command = Command::new(&self.program);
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

    pub fn start(&mut self) -> usize {
        // While another test starts a program, that one has the files open that
        // this test wrote for a moment, such as a copy of Ruvi.
        until("nothing writes the program", || {
            match self.command().spawn() {
                Ok(child) => self.started.push(child),
                Err(err) if err.kind() == ErrorKind::ExecutableFileBusy => return false,
                Err(err) => panic!("{}: {err}", self.program.display()),
            }
            true
        });
        self.started.len() - 1
    }

    pub fn socket(&self) -> Option<PathBuf> {
        let entries = std::fs::read_dir(self.runtime().join("ruvi")).ok()?;
        let mut paths = entries.map(|entry| entry.unwrap().path());
        paths.find(|path| path.extension().is_some_and(|end| end == "sock"))
    }

    /// What a window must know to be heard.
    pub fn key(&self) -> String {
        std::fs::read_to_string(self.socket().unwrap().with_extension("key")).unwrap()
    }

    /// Connects once a process listens.
    pub fn connect(&self) -> UnixStream {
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
    pub fn window(&self, hello: &str) -> (UnixStream, String) {
        let mut stream = self.connect();
        // The key goes first: it is hexadecimal, while the config directory can
        // have "KEY" in its name.
        let hello = hello.replace("KEY", &self.key());
        let hello = hello.replace("CONFIG", &self.config());
        let _ = stream.write_all(hello.as_bytes());
        let answer = read_line(&stream);
        (stream, answer)
    }

    pub fn ended(&mut self, process: usize) -> Option<ExitStatus> {
        self.started[process].try_wait().unwrap()
    }

    pub fn wait(&mut self, process: usize) -> ExitStatus {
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

pub fn until(what: &str, mut done: impl FnMut() -> bool) {
    let end = Instant::now() + WAIT_LIMIT;
    while !done() {
        assert!(Instant::now() < end, "timed out: {what}");
        std::thread::sleep(TICK);
    }
}

pub fn read_line(stream: &UnixStream) -> String {
    let mut line = String::new();
    let _ = BufReader::new(stream).read_line(&mut line);
    line
}

pub fn version() -> [u64; 3] {
    let mut parts = env!("CARGO_PKG_VERSION").split(['.', '-']);
    [(); 3].map(|()| parts.next().unwrap().parse().unwrap())
}

/// A hello. [`User::window`] puts the key and the config directory in it.
pub fn hello(protocol: u32, version: [u64; 3]) -> String {
    format!(
        "{{\"protocol\":{protocol},\"version\":{version:?},\"key\":\"KEY\",\"starts\":true,\"config\":\"CONFIG\"}}\n"
    )
}

/// What a window of this Ruvi says.
pub fn hi() -> String {
    hello(1, version())
}

pub fn mode(path: &Path) -> u32 {
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}
