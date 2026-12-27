//! Shared helpers of the Linux sandbox end-to-end tests: a probe that a
//! test binary re-runs inside `ruvi --sandbox-exec` (and `bwrap`), and a
//! temporary world of data, project and outside directories.
//!
//! Skips gracefully when Landlock or `bwrap` is unavailable locally, except
//! on GitHub Actions where CI installs both.

use std::io::{ErrorKind, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use ruvi_core::plugin_api::Capability;
use ruvi_core::sandbox::{
    BUBBLEWRAP_PROGRAM, OwnFiles, PluginSandbox, ProjectRoot, ReportLine, SandboxLauncher,
    SandboxReport, find_program,
};

/// Environment variable that turns this test binary into the sandbox probe.
pub const PROBE_ENV: &str = "RUVI_SANDBOX_CAPS_PROBE";
/// Probe test name passed to the test harness when re-executing this binary.
pub const PROBE_TEST: &str = "probe";
/// Probe exit code: action succeeded.
pub const ALLOWED: i32 = 0;
/// Probe exit code: kernel refused (`EACCES`/`EPERM`/`EROFS`).
pub const DENIED: i32 = 13;
/// Probe exit code: path does not exist or connection refused in this namespace.
pub const UNREACHABLE: i32 = 2;
/// Probe exit code: target already exists (e.g. `mkdir` on a masked mountpoint).
pub const ALREADY_EXISTS: i32 = 17;
/// Probe exit code: unexpected failure in the probe itself.
pub const OTHER_ERROR: i32 = 1;
/// Line printed by the `serve_unix` probe once listening.
pub const READY_LINE: &str = "READY";
/// Prefix echoed back by `serve_unix`.
pub const ECHO_PREFIX: &[u8] = b"echo:";
/// Payload sent by the host client to the sandboxed Unix socket server.
pub const CLIENT_PING: &[u8] = b"ping";
/// Maximum probe echo buffer size in bytes.
pub const ECHO_BUF_LEN: usize = 64;
/// Separates the two paths of a `git_worktree` or `rename` probe.
pub const GIT_PROBE_SEPARATOR: char = '|';
/// Branch the `git_worktree` probe creates.
pub const GIT_PROBE_BRANCH: &str = "agent/e2e";
/// File the `git_worktree` probe commits.
const GIT_PROBE_FILE: &str = "agent.txt";

/// Runs inside the sandbox when [`PROBE_ENV`] is set; no-op otherwise.
/// Each test binary calls it from its own `probe` test.
pub fn run_probe() {
    let Ok(action) = std::env::var(PROBE_ENV) else {
        return;
    };
    let (kind, arg) = action.split_once(':').expect("kind:arg");
    if kind == "serve_unix" {
        serve_unix(arg);
    }
    if kind == "git_worktree" {
        git_worktree(arg);
    }
    let result = match kind {
        "noop" => Ok(()),
        "read" => std::fs::read(arg).map(drop),
        "write" => std::fs::write(arg, b"x"),
        "mkdir" => std::fs::create_dir(arg),
        "symlink" => std::os::unix::fs::symlink("target", arg),
        "rename" => {
            let (from, to) = arg.split_once(GIT_PROBE_SEPARATOR).expect("from|to");
            std::fs::rename(from, to)
        }
        "mkfifo" => match Command::new("mkfifo").arg(arg).status() {
            Ok(status) if !status.success() => Err(ErrorKind::PermissionDenied.into()),
            other => other.map(drop),
        },
        "bind_unix" => UnixListener::bind(arg).map(drop),
        "connect_unix" => UnixStream::connect(arg).map(drop),
        "connect_tcp" => std::net::TcpStream::connect(arg).map(drop),
        "run" => Command::new(arg).status().map(drop),
        "unshare_user" => match Command::new("unshare").args(["--user", "true"]).status() {
            Ok(status) if !status.success() => Err(ErrorKind::PermissionDenied.into()),
            other => other.map(drop),
        },
        _ => panic!("unknown probe {kind}"),
    };
    let code = match result {
        Ok(()) => ALLOWED,
        Err(err)
            if matches!(
                err.kind(),
                ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem
            ) =>
        {
            DENIED
        }
        Err(err)
            if matches!(
                err.kind(),
                ErrorKind::NotFound | ErrorKind::ConnectionRefused
            ) =>
        {
            UNREACHABLE
        }
        Err(err) if err.kind() == ErrorKind::AlreadyExists => ALREADY_EXISTS,
        // From one mount to another.
        Err(err) if err.kind() == ErrorKind::CrossesDevices => DENIED,
        Err(err) => {
            eprintln!("probe {action}: {err}");
            OTHER_ERROR
        }
    };
    std::process::exit(code);
}

/// Does what a harness plugin does with `git-write` (decision 0008), with
/// the host's git config ignored: makes a git directory of its own that
/// shares the data of the one before [`GIT_PROBE_SEPARATOR`], adds a worktree
/// of it at the checkout after the separator, commits a file there, locks and
/// unlocks the worktree, and exits [`ALLOWED`]. Any failing git command exits [`OTHER_ERROR`] with its
/// output.
fn git_worktree(arg: &str) -> ! {
    let (git_dir, checkout) = arg
        .split_once(GIT_PROBE_SEPARATOR)
        .expect("git_dir|checkout");
    let git = |cwd: &str, args: &[&str]| {
        let out = Command::new("git")
            .current_dir(cwd)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .args(["-c", "user.name=ruvi", "-c", "user.email=ruvi@localhost"])
            .args(["-c", "commit.gpgsign=false"])
            .args(args)
            .output();
        match out {
            Ok(out) if out.status.success() => {}
            Ok(out) => {
                eprintln!("git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
                std::process::exit(OTHER_ERROR);
            }
            Err(err) => {
                eprintln!("git {args:?}: {err}");
                std::process::exit(OTHER_ERROR);
            }
        }
    };
    let parent = Path::new(checkout).parent().expect("checkout parent");
    let own = parent.join("git");
    share_git_data(Path::new(git_dir), &own).expect("a git directory of its own");
    let git_dir_arg = format!("--git-dir={}", path(&own));
    let parent = parent.to_str().expect("utf-8 path");
    let head = std::fs::read_to_string(Path::new(git_dir).join("HEAD")).expect("HEAD");
    let start = head.trim_end().trim_start_matches("ref: ");
    git(
        parent,
        &[
            &git_dir_arg,
            "worktree",
            "add",
            "-qb",
            GIT_PROBE_BRANCH,
            checkout,
            start,
        ],
    );
    std::fs::write(Path::new(checkout).join(GIT_PROBE_FILE), b"agent").expect("write");
    git(checkout, &["add", GIT_PROBE_FILE]);
    git(checkout, &["commit", "-q", "-m", "agent checkpoint"]);
    git(
        parent,
        &[
            &git_dir_arg,
            "worktree",
            "lock",
            "--reason",
            "e2e",
            checkout,
        ],
    );
    git(parent, &[&git_dir_arg, "worktree", "unlock", checkout]);
    std::process::exit(ALLOWED);
}

/// Makes the git directory `own`, which uses the branches and objects of
/// `shared` and keeps the records of its own worktrees, like Git's
/// `git-new-workdir` (`:help plugin-sandbox`).
fn share_git_data(shared: &Path, own: &Path) -> std::io::Result<()> {
    std::fs::create_dir(own)?;
    for name in [
        "objects",
        "refs",
        "packed-refs",
        "config",
        "info",
        "shallow",
    ] {
        std::os::unix::fs::symlink(shared.join(name), own.join(name))?;
    }
    std::fs::write(own.join("HEAD"), "ref: refs/heads/none\n")
}

/// Binds a Unix socket, announces readiness, serves one echo client, and exits.
fn serve_unix(socket_path: &str) -> ! {
    let listener = match UnixListener::bind(socket_path) {
        Ok(listener) => listener,
        Err(err) => {
            eprintln!("serve_unix bind failed: {err}");
            std::process::exit(OTHER_ERROR);
        }
    };
    println!("{READY_LINE}");
    let _ = std::io::stdout().flush();
    let Ok((mut stream, _)) = listener.accept() else {
        std::process::exit(OTHER_ERROR);
    };
    let mut buf = [0_u8; ECHO_BUF_LEN];
    let Ok(len) = stream.read(&mut buf) else {
        std::process::exit(OTHER_ERROR);
    };
    let _ = stream.write_all(ECHO_PREFIX);
    let _ = stream.write_all(&buf[..len]);
    std::process::exit(ALLOWED);
}

pub fn blocked(code: i32) -> bool {
    code == DENIED || code == UNREACHABLE
}

pub fn bubblewrap() -> Option<PathBuf> {
    let found = find_program(
        BUBBLEWRAP_PROGRAM,
        Path::new("/"),
        std::env::var_os("PATH").as_deref(),
    );
    assert!(
        found.is_some() || std::env::var_os("GITHUB_ACTIONS").is_none(),
        "the CI must install bubblewrap"
    );
    found
}

pub fn launchers() -> Vec<SandboxLauncher> {
    let trampoline = PathBuf::from(env!("CARGO_BIN_EXE_ruvi"));
    let mut all = vec![SandboxLauncher {
        trampoline: trampoline.clone(),
        ..SandboxLauncher::default()
    }];
    if bubblewrap().is_some() {
        all.push(SandboxLauncher::new(
            trampoline,
            std::env::var_os("PATH").as_deref(),
        ));
    } else {
        eprintln!("bubblewrap not installed: testing Landlock alone");
    }
    all
}

pub fn layered() -> Option<SandboxLauncher> {
    launchers().into_iter().find(|l| l.bubblewrap.is_some())
}

pub struct World {
    _dir: tempfile::TempDir,
    pub data: PathBuf,
    pub project: PathBuf,
    pub outside: PathBuf,
}

impl World {
    pub fn new() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let data = dir.path().join("data");
        let project = dir.path().join("project");
        let outside = dir.path().join("outside");
        for d in [&data, &project, &outside] {
            std::fs::create_dir(d).expect("mkdir");
        }
        std::fs::write(project.join("file.txt"), b"project").expect("write");
        Self {
            _dir: dir,
            data,
            project,
            outside,
        }
    }

    pub fn command(
        &self,
        launcher: &SandboxLauncher,
        granted: &[Capability],
        action: &str,
    ) -> Command {
        let me = std::env::current_exe().expect("test binary");
        let path_var = std::env::var_os("PATH");
        let policy = PluginSandbox {
            source: me.parent().expect("dir"),
            data_dir: &self.data,
            root: Some(&ProjectRoot::new(&self.project)),
            granted,
            own_files: &OwnFiles::default(),
            program: &me,
            path_var: path_var.as_deref(),
            home: None,
        }
        .policy()
        .expect("a policy");
        let line = launcher.command_line(&policy, &me);
        let (executable, args) = line.split_first().expect("a command line");
        let mut cmd = Command::new(executable);
        cmd.args(args)
            .args([PROBE_TEST, "--exact", "--nocapture"])
            .env(PROBE_ENV, action);
        cmd
    }

    pub fn run_with(
        &self,
        launcher: &SandboxLauncher,
        granted: &[Capability],
        action: &str,
    ) -> Output {
        self.command(launcher, granted, action)
            .output()
            .expect("run trampoline")
    }

    pub fn verdict(&self, launcher: &SandboxLauncher, granted: &[Capability], action: &str) -> i32 {
        let out = self.run_with(launcher, granted, action);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            matches!(
                SandboxReport::parse_line(stderr.lines().next().unwrap_or("")),
                Some(ReportLine::Report(_))
            ),
            "no report from the trampoline: {stderr}"
        );
        let code = out.status.code().expect("exit code");
        assert_ne!(code, OTHER_ERROR, "probe {action} broke: {stderr}");
        code
    }

    pub fn probe_path(
        &self,
        launcher: &SandboxLauncher,
        granted: &[Capability],
        kind: &str,
        target: &Path,
    ) -> i32 {
        self.verdict(launcher, granted, &format!("{kind}:{}", path(target)))
    }
}

pub fn landlock_abi() -> Option<u32> {
    let plain = SandboxLauncher {
        trampoline: PathBuf::from(env!("CARGO_BIN_EXE_ruvi")),
        ..SandboxLauncher::default()
    };
    let out = World::new().run_with(&plain, &[], "noop:");
    let stderr = String::from_utf8_lossy(&out.stderr);
    let abi = match SandboxReport::parse_line(stderr.lines().next().unwrap_or("")) {
        Some(ReportLine::Report(report)) => report.landlock_abi,
        other => panic!("trampoline failed: {other:?} / {stderr}"),
    };
    if abi > 0 {
        return Some(abi);
    }
    assert!(
        std::env::var_os("GITHUB_ACTIONS").is_none(),
        "the CI kernel must have Landlock"
    );
    eprintln!("skipped: this kernel has no Landlock");
    None
}

pub fn path(p: &Path) -> String {
    p.to_str().expect("utf-8 path").to_owned()
}
