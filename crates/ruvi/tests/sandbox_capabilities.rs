//! End-to-end Linux tests for `listen-local` and `git-write` sandbox
//! enforcement (`ruvi --sandbox-exec` + `bwrap`).
//!
//! Matches the self-re-exec probe pattern of `sandbox_exec.rs`: skips
//! gracefully when Landlock or `bwrap` is unavailable locally, except on
//! GitHub Actions where CI installs both.
#![cfg(target_os = "linux")]

use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use ruvi_core::plugin_api::Capability;
use ruvi_core::sandbox::{
    BUBBLEWRAP_PROGRAM, GIT_CONFIG_FILE, GIT_DIR, GIT_HOOKS_DIR, PluginSandbox, ReportLine,
    SandboxLauncher, SandboxReport, find_program,
};

/// Environment variable that turns this test binary into the sandbox probe.
const PROBE_ENV: &str = "RUVI_SANDBOX_CAPS_PROBE";
/// Probe test name passed to the test harness when re-executing this binary.
const PROBE_TEST: &str = "probe";
/// Probe exit code: action succeeded.
const ALLOWED: i32 = 0;
/// Probe exit code: kernel refused (`EACCES`/`EPERM`/`EROFS`).
const DENIED: i32 = 13;
/// Probe exit code: path does not exist or connection refused in this namespace.
const UNREACHABLE: i32 = 2;
/// Probe exit code: target already exists (e.g. `mkdir` on a masked mountpoint).
const ALREADY_EXISTS: i32 = 17;
/// Probe exit code: unexpected failure in the probe itself.
const OTHER_ERROR: i32 = 1;
/// Line printed by the `serve_unix` probe once listening.
const READY_LINE: &str = "READY";
/// Prefix echoed back by `serve_unix`.
const ECHO_PREFIX: &[u8] = b"echo:";
/// Payload sent by the host client to the sandboxed Unix socket server.
const CLIENT_PING: &[u8] = b"ping";
/// Maximum probe echo buffer size in bytes.
const ECHO_BUF_LEN: usize = 64;

/// Runs inside the sandbox when [`PROBE_ENV`] is set; no-op otherwise.
#[test]
fn probe() {
    let Ok(action) = std::env::var(PROBE_ENV) else {
        return;
    };
    let (kind, arg) = action.split_once(':').expect("kind:arg");
    if kind == "serve_unix" {
        serve_unix(arg);
    }
    let result = match kind {
        "noop" => Ok(()),
        "read" => std::fs::read(arg).map(drop),
        "write" => std::fs::write(arg, b"x"),
        "mkdir" => std::fs::create_dir(arg),
        "bind_unix" => UnixListener::bind(arg).map(drop),
        "connect_unix" => UnixStream::connect(arg).map(drop),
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
        Err(err) => {
            eprintln!("probe {action}: {err}");
            OTHER_ERROR
        }
    };
    std::process::exit(code);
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

fn blocked(code: i32) -> bool {
    code == DENIED || code == UNREACHABLE
}

fn bubblewrap() -> Option<PathBuf> {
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

fn launchers() -> Vec<SandboxLauncher> {
    let trampoline = PathBuf::from(env!("CARGO_BIN_EXE_ruvi"));
    let mut all = vec![SandboxLauncher {
        trampoline: trampoline.clone(),
        bubblewrap: None,
    }];
    if let Some(bwrap) = bubblewrap() {
        all.push(SandboxLauncher {
            trampoline,
            bubblewrap: Some(bwrap),
        });
    } else {
        eprintln!("bubblewrap not installed: testing Landlock alone");
    }
    all
}

fn layered() -> Option<SandboxLauncher> {
    launchers().into_iter().find(|l| l.bubblewrap.is_some())
}

struct World {
    _dir: tempfile::TempDir,
    data: PathBuf,
    project: PathBuf,
    outside: PathBuf,
}

impl World {
    fn new() -> Self {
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

    fn command(&self, launcher: &SandboxLauncher, granted: &[Capability], action: &str) -> Command {
        let me = std::env::current_exe().expect("test binary");
        let path_var = std::env::var_os("PATH");
        let policy = PluginSandbox {
            source: me.parent().expect("dir"),
            data_dir: &self.data,
            root: Some(&self.project),
            granted,
            program: &me,
            path_var: path_var.as_deref(),
            home: None,
        }
        .policy();
        let line = launcher.command_line(&policy, &me);
        let (executable, args) = line.split_first().expect("a command line");
        let mut cmd = Command::new(executable);
        cmd.args(args)
            .args([PROBE_TEST, "--exact", "--nocapture"])
            .env(PROBE_ENV, action);
        cmd
    }

    fn run_with(&self, launcher: &SandboxLauncher, granted: &[Capability], action: &str) -> Output {
        self.command(launcher, granted, action)
            .output()
            .expect("run trampoline")
    }

    fn verdict(&self, launcher: &SandboxLauncher, granted: &[Capability], action: &str) -> i32 {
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

    fn probe_path(
        &self,
        launcher: &SandboxLauncher,
        granted: &[Capability],
        kind: &str,
        target: &Path,
    ) -> i32 {
        self.verdict(launcher, granted, &format!("{kind}:{}", path(target)))
    }
}

fn landlock_abi() -> Option<u32> {
    let plain = SandboxLauncher {
        trampoline: PathBuf::from(env!("CARGO_BIN_EXE_ruvi")),
        bubblewrap: None,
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

fn path(p: &Path) -> String {
    p.to_str().expect("utf-8 path").to_owned()
}

/// Creating a Unix socket in `data_dir` fails without `listen-local`, succeeds
/// with `listen-local`, and still fails outside `data_dir` (even in a writable
/// project root).
#[test]
fn listen_local_controls_unix_socket_creation() {
    if landlock_abi().is_none() {
        return;
    }
    for l in &launchers() {
        let w = World::new();
        let data_sock = w.data.join("plugin.sock");
        let project_sock = w.project.join("project.sock");
        let outside_sock = w.outside.join("outside.sock");
        assert_eq!(w.probe_path(l, &[], "bind_unix", &data_sock), DENIED);
        assert_eq!(
            w.probe_path(l, &[Capability::ListenLocal], "bind_unix", &data_sock),
            ALLOWED
        );
        let both = [Capability::ListenLocal, Capability::ProjectWrite];
        assert_eq!(w.probe_path(l, &both, "bind_unix", &project_sock), DENIED);
        assert!(blocked(w.probe_path(
            l,
            &[Capability::ListenLocal],
            "bind_unix",
            &outside_sock
        )));
    }
}

/// Under bubblewrap, a host client outside the sandbox can connect to a Unix
/// socket created inside `data_dir` with `listen-local`, while host sockets
/// outside `data_dir` remain invisible to the plugin.
#[test]
fn listen_local_allows_host_clients_while_hiding_host_sockets() {
    if landlock_abi().is_none() {
        return;
    }
    let Some(l) = layered() else { return };
    let w = World::new();
    let host_sock = w.outside.join("host.sock");
    let _host_listener = UnixListener::bind(&host_sock).expect("bind host socket");
    assert!(blocked(w.probe_path(
        &l,
        &[Capability::ListenLocal],
        "connect_unix",
        &host_sock
    )));

    let sock = w.data.join("mcp.sock");
    let mut child = w
        .command(
            &l,
            &[Capability::ListenLocal],
            &format!("serve_unix:{}", path(&sock)),
        )
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn sandboxed unix server");
    let mut stdout = BufReader::new(child.stdout.take().expect("stdout"));
    let mut ready = false;
    let mut line = String::new();
    while stdout.read_line(&mut line).expect("read stdout") > 0 {
        if line.trim() == READY_LINE {
            ready = true;
            break;
        }
        line.clear();
    }
    if !ready {
        let mut stderr = String::new();
        let _ = child
            .stderr
            .take()
            .expect("stderr")
            .read_to_string(&mut stderr);
        panic!("sandboxed unix server exited before READY: {stderr}");
    }

    let mut client = UnixStream::connect(&sock).expect("host connects to plugin socket");
    client.write_all(CLIENT_PING).expect("write ping");
    let mut reply = Vec::new();
    client.read_to_end(&mut reply).expect("read echo");
    let expected: Vec<u8> = [ECHO_PREFIX, CLIENT_PING].concat();
    assert_eq!(reply, expected);

    let status = child.wait().expect("wait server");
    assert!(status.success(), "server exited with {status}");
}

/// With `git-write` under bubblewrap, writing refs/files in `.git/` succeeds
/// while `.git/config` and existing `.git/hooks/` stay strictly read-only.
#[test]
fn git_write_protects_config_and_existing_hooks() {
    if landlock_abi().is_none() {
        return;
    }
    let Some(l) = layered() else { return };
    let w = World::new();
    let git = w.project.join(GIT_DIR);
    let hooks = git.join(GIT_HOOKS_DIR);
    let config = git.join(GIT_CONFIG_FILE);
    std::fs::create_dir_all(&hooks).expect("mkdir hooks");
    std::fs::write(&config, b"[core]\n").expect("write config");
    std::fs::write(hooks.join("existing"), b"#!/bin/sh\n").expect("write hook");

    let rw = [Capability::ProjectWrite, Capability::GitWrite];
    let hook_file = hooks.join("pre-commit");
    assert_eq!(w.probe_path(&l, &rw, "write", &git.join("ref1")), ALLOWED);
    assert_eq!(w.probe_path(&l, &rw, "write", &config), DENIED);
    assert_eq!(w.probe_path(&l, &rw, "write", &hook_file), DENIED);
    assert_eq!(w.probe_path(&l, &rw, "read", &config), ALLOWED);
    assert_eq!(
        w.probe_path(&l, &rw, "read", &hooks.join("existing")),
        ALLOWED
    );

    // `project-read` + `git-write`: `.git` writable, project root read-only.
    let ro = [Capability::ProjectRead, Capability::GitWrite];
    assert_eq!(w.probe_path(&l, &ro, "write", &git.join("ref2")), ALLOWED);
    assert_eq!(
        w.probe_path(&l, &ro, "write", &w.project.join("file.txt")),
        DENIED
    );
    assert_eq!(w.probe_path(&l, &ro, "write", &config), DENIED);
    assert_eq!(w.probe_path(&l, &ro, "write", &hook_file), DENIED);
}

/// When `.git/hooks` (or `.git/config`) does not exist yet under `git-write`,
/// bubblewrap masks it read-only so the plugin cannot create `.git/hooks` or
/// plant a hook or config file.
#[test]
fn git_write_protects_missing_hooks_and_config() {
    if landlock_abi().is_none() {
        return;
    }
    let Some(l) = layered() else { return };
    let rw = [Capability::ProjectWrite, Capability::GitWrite];
    let missing_hooks_world = |with_config: bool| {
        let w = World::new();
        let git = w.project.join(GIT_DIR);
        std::fs::create_dir(&git).expect("mkdir .git");
        if with_config {
            std::fs::write(git.join(GIT_CONFIG_FILE), b"[core]\n").expect("write config");
        }
        w
    };

    // Each check starts with `.git/hooks` genuinely absent on the host so
    // bubblewrap exercises the empty read-only tmpfs mount path every time.
    let w = missing_hooks_world(true);
    let git = w.project.join(GIT_DIR);
    assert_eq!(w.probe_path(&l, &rw, "write", &git.join("ref1")), ALLOWED);

    let w = missing_hooks_world(true);
    let hooks = w.project.join(GIT_DIR).join(GIT_HOOKS_DIR);
    assert!(!hooks.exists());
    assert_eq!(w.probe_path(&l, &rw, "mkdir", &hooks), ALREADY_EXISTS);

    let w = missing_hooks_world(true);
    let hooks = w.project.join(GIT_DIR).join(GIT_HOOKS_DIR);
    assert!(!hooks.exists());
    assert_eq!(
        w.probe_path(&l, &rw, "write", &hooks.join("pre-commit")),
        DENIED
    );

    let w = missing_hooks_world(true);
    assert_eq!(
        w.probe_path(
            &l,
            &rw,
            "write",
            &w.project.join(GIT_DIR).join(GIT_CONFIG_FILE)
        ),
        DENIED
    );

    // Also verify a repo missing both `.git/config` and `.git/hooks`.
    let w = missing_hooks_world(false);
    let config = w.project.join(GIT_DIR).join(GIT_CONFIG_FILE);
    assert!(!config.exists());
    assert_eq!(w.probe_path(&l, &rw, "write", &config), DENIED);

    let w = missing_hooks_world(false);
    let hooks = w.project.join(GIT_DIR).join(GIT_HOOKS_DIR);
    assert!(!hooks.exists());
    assert_eq!(
        w.probe_path(&l, &rw, "write", &hooks.join("pre-commit")),
        DENIED
    );
}

/// Worktree `.git` files and projects without `.git` do not panic or break
/// bubblewrap setup when `git-write` is granted.
#[test]
fn git_write_handles_worktree_file_and_missing_git_gracefully() {
    if landlock_abi().is_none() {
        return;
    }
    let Some(l) = layered() else { return };
    let rw = [Capability::ProjectWrite, Capability::GitWrite];

    let wt = World::new();
    let git_file = wt.project.join(GIT_DIR);
    std::fs::write(&git_file, b"gitdir: /main/.git/worktrees/wt\n").expect("write .git file");
    assert_eq!(wt.verdict(&l, &rw, "noop:"), ALLOWED);
    assert_eq!(wt.verdict(&l, &[Capability::GitWrite], "noop:"), ALLOWED);
    assert_eq!(
        wt.probe_path(&l, &rw, "write", &wt.project.join("file.txt")),
        ALLOWED
    );
    assert_eq!(wt.probe_path(&l, &rw, "write", &git_file), DENIED);

    let plain = World::new();
    assert_eq!(plain.verdict(&l, &rw, "noop:"), ALLOWED);
    assert!(!plain.project.join(GIT_DIR).exists());
}
