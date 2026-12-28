//! A service that asks for sandboxes, and the part of Ruvi that answers it,
//! for the end-to-end tests of decision 0068.

use std::fs::File;
use std::io::{PipeReader, Read, pipe};
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};
use std::thread;

use ruvi_core::plugin_api::Capability;
use ruvi_core::sandbox::{
    BUBBLEWRAP_PROGRAM, OwnFiles, PluginSandbox, ProjectRoot, ServiceBubblewrap, ServiceGrants,
    Trampoline, find_program, sign_of_life,
};
use ruvi_plugin_sdk::services::{
    Files, Lines, Mount, Sandbox, SandboxRequest, ServiceRequest, StartError, Wait, WaitError,
};
use ruvi_protocols::service_sandbox::SandboxBroker;

use crate::needs::{self, Need};

pub const GRANTED: &[Capability] = &[
    Capability::Exec,
    Capability::ProjectRead,
    Capability::ListenLocal,
];

const RUVI: &str = env!("CARGO_BIN_EXE_ruvi");

/// Without it no sandbox starts anything.
static RUVI_LIVES: LazyLock<File> =
    LazyLock::new(|| sign_of_life(Path::new(RUVI)).expect("sign of life"));

/// How a sandbox ended.
#[derive(Debug, PartialEq, Eq)]
pub struct Outcome {
    pub code: i32,
    pub out: String,
    pub err: String,
}

/// Why a request has no [`Outcome`].
#[derive(Debug, PartialEq, Eq)]
pub enum NoOutcome {
    Refused(String),
    NotStarted(String),
}

/// The folders of a service, its connection to Ruvi, and Ruvi's answers.
pub struct Service {
    _dir: tempfile::TempDir,
    base: PathBuf,
    pub broker: Arc<SandboxBroker>,
    /// Without it no sandbox starts anything. For a program of its own.
    _lives: Option<File>,
}

impl Service {
    /// `None` where this machine can't run these tests. CI always can.
    pub fn new() -> Option<Self> {
        Self::with(Path::new(RUVI), GRANTED)
    }

    /// With another `program` as the trampoline, and other permissions.
    pub fn with(program: &Path, granted: &[Capability]) -> Option<Self> {
        let bubblewrap = bubblewrap()?;
        let dir = tempfile::tempdir().expect("tempdir");
        let base = dir.path().canonicalize().expect("real path");
        for name in [
            "data/work",
            "project/src",
            "project/.git/objects",
            "project/.git/hooks",
            "secret",
            "sockets",
            "plugin",
        ] {
            std::fs::create_dir_all(base.join(name)).expect("mkdir");
        }
        for (file, text) in [
            ("project/file", "project"),
            ("project/.git/config", "config"),
            ("secret/key", "secret"),
        ] {
            std::fs::write(base.join(file), text).expect("write");
        }
        let me = std::env::current_exe().expect("test program");
        let policy = PluginSandbox {
            source: me.parent().expect("folder"),
            data_dir: &base.join("data"),
            root: Some(&ProjectRoot::new(&base.join("project"))),
            granted,
            own_files: &OwnFiles::default(),
            program: &me,
            path_var: None,
            home: None,
        }
        .policy()
        .expect("policy");
        let grants = ServiceGrants::new(&policy, &[base.join("sockets")]).expect("grants");
        let lives = if program == Path::new(RUVI) {
            LazyLock::force(&RUVI_LIVES);
            None
        } else {
            Some(sign_of_life(program).expect("sign of life"))
        };
        let trampoline = Trampoline::open(program).expect("trampoline");
        let broker = SandboxBroker::new(bubblewrap, trampoline, grants).expect("broker");
        let listener = UnixListener::bind(base.join("sockets/ask")).expect("socket");
        let answers = Arc::clone(&broker);
        thread::spawn(move || {
            for stream in listener.incoming() {
                let broker = Arc::clone(&answers);
                let mut lines = Lines::new(stream.expect("connection"));
                thread::spawn(move || {
                    let line = lines.next(Wait::Forever).expect("line").expect("request");
                    let Ok(ServiceRequest::Run(request)) = serde_json::from_slice(&line.text)
                    else {
                        return;
                    };
                    let _ = broker.serve(&lines, request, line.descriptors);
                });
            }
        });
        Some(Self {
            _dir: dir,
            base,
            broker,
            _lives: lives,
        })
    }

    pub fn at(&self, name: &str) -> PathBuf {
        self.base.join(name)
    }

    pub fn socket(&self) -> PathBuf {
        self.at("sockets/ask")
    }

    pub fn mount(&self, source: &str, dest: impl Into<PathBuf>, write: bool) -> Mount {
        Mount {
            source: Some(self.at(source)),
            dest: dest.into(),
            write,
        }
    }

    pub fn start(&self, request: SandboxRequest, files: &Files) -> Result<Sandbox, StartError> {
        Sandbox::start(&self.socket(), request, files)
    }

    /// Runs `request` until it ends, with nothing to read.
    pub fn try_run(&self, request: SandboxRequest) -> Result<Outcome, NoOutcome> {
        let (out, stdout) = pipe().expect("pipe");
        let (err, stderr) = pipe().expect("pipe");
        let files = Files {
            stdin: None,
            stdout: Some(stdout.into()),
            stderr: Some(stderr.into()),
        };
        let mut sandbox = match self.start(request, &files) {
            Ok(sandbox) => sandbox,
            Err(StartError::Refused(reason)) => return Err(NoOutcome::Refused(reason)),
            Err(StartError::Io(error)) => panic!("{error}"),
        };
        drop(files);
        let (out, err) = (read_all(out), read_all(err));
        let (out, err) = (out.join().expect("output"), err.join().expect("errors"));
        match sandbox.wait() {
            Ok(code) => Ok(Outcome { code, out, err }),
            Err(WaitError::NotStarted(reason)) => {
                // Nothing may be said in the program's name.
                assert_eq!((out.as_str(), err.as_str()), ("", ""), "{reason}");
                Err(NoOutcome::NotStarted(reason))
            }
            Err(WaitError::Io(error)) => panic!("{error}"),
        }
    }

    pub fn run(&self, request: SandboxRequest) -> Outcome {
        self.try_run(request).expect("a sandbox")
    }

    /// What `script` prints, with `change` of its request.
    pub fn sh(&self, script: &str, change: impl FnOnce(&mut SandboxRequest)) -> String {
        let mut request = shell(script);
        change(&mut request);
        let ended = self.run(request);
        assert_eq!(ended.code, 0, "{ended:?}");
        ended.out
    }

    /// Why the program of `request` never ran, though nothing refused it.
    pub fn failure(&self, request: SandboxRequest) -> String {
        match self.try_run(request) {
            Err(NoOutcome::NotStarted(reason)) => reason,
            other => panic!("not a failed start: {other:?}"),
        }
    }

    /// Why `request` with `files` isn't run.
    pub fn refusal(&self, request: SandboxRequest, files: &Files) -> String {
        match self.start(request, files) {
            Err(StartError::Refused(reason)) => reason,
            other => panic!("not refused: {other:?}"),
        }
    }
}

/// A request to run the shell command `script`, which sees the system.
pub fn shell(script: &str) -> SandboxRequest {
    SandboxRequest {
        program: "/bin/sh".to_owned(),
        args: vec!["-c".to_owned(), script.to_owned()],
        env: [("PATH".to_owned(), "/usr/bin:/bin".to_owned())].into(),
        working_dir: "/".into(),
        read: system(),
        execute: system(),
        write: vec!["/dev/null".into()],
        ..SandboxRequest::default()
    }
}

/// The folders with the system's programs and libraries.
pub fn system() -> Vec<PathBuf> {
    let dirs = ["/usr", "/bin", "/lib", "/lib64", "/nix/store"];
    dirs.map(PathBuf::from).into()
}

pub fn read_all(mut from: PipeReader) -> thread::JoinHandle<String> {
    thread::spawn(move || {
        let mut text = String::new();
        from.read_to_string(&mut text).expect("text");
        text
    })
}

pub fn open(path: &Path) -> OwnedFd {
    File::open(path).expect("open").into()
}

/// The bubblewrap of this machine, checked. On GitHub Actions it must be there
/// and be fit for this.
fn bubblewrap() -> Option<ServiceBubblewrap> {
    if !needs::available(&[Need::NestedSandbox, Need::UnixSocket]) {
        return None;
    }
    let path_var = std::env::var_os("PATH");
    let found = find_program(BUBBLEWRAP_PROGRAM, Path::new("/"), path_var.as_deref());
    let checked = found
        .ok_or_else(|| "bubblewrap isn't installed".to_owned())
        .and_then(|path| ServiceBubblewrap::check(&path).map_err(|e| e.to_string()));
    match checked {
        Ok(bubblewrap) => Some(bubblewrap),
        Err(why) => {
            assert!(std::env::var_os("GITHUB_ACTIONS").is_none(), "in CI: {why}");
            eprintln!("skipped: {why}");
            None
        }
    }
}
