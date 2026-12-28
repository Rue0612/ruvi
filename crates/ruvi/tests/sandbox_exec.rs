//! End-to-end tests of the Linux plugin sandbox (`ruvi --sandbox-exec`).
//!
//! Each test runs the real trampoline with the real plugin policy
//! (`PluginSandbox::policy`), and the sandboxed "plugin" is this very test
//! binary re-run as a probe: it tries one thing (read, write, run a program,
//! connect) and says through its exit code whether the kernel allowed it.
//! This proves that what the policy leaves out is really denied, not only
//! that the policy lists the right paths.
//!
//! Every test runs twice when bubblewrap (`bwrap`) is installed: through
//! the trampoline alone (Landlock) and inside bubblewrap (Landlock plus
//! namespaces, decision 0009). The tests of the holes only bubblewrap
//! closes (Unix sockets, `.git`) run in the second mode only; UDP is in
//! `sandbox_sites.rs`.
//!
//! Without Landlock in the kernel the tests are skipped, and without
//! bubblewrap the second mode is, except on GitHub Actions, where the
//! runner has both and a skip would hide a bug.
#![cfg(target_os = "linux")]

#[path = "../../test-support/needs.rs"]
mod needs;

use needs::Need;
use std::net::TcpListener;
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::Duration;

use ruvi_core::packages::services::service_dir;
use ruvi_core::plugin_api::Capability;
use ruvi_core::sandbox::{
    BUBBLEWRAP_PROGRAM, NETWORK_MIN_LANDLOCK_ABI, OwnFiles, PluginSandbox, ProjectRoot, ReportLine,
    SANDBOX_EXEC_FLAG, SandboxLauncher, SandboxReport, find_program,
};

#[path = "sandbox_exec/world.rs"]
mod world;

use world::World;

/// Environment variable that turns this test binary into the probe.
const PROBE_ENV: &str = "RUVI_SANDBOX_PROBE";
/// Probe exit code: the action worked.
const ALLOWED: i32 = 0;
/// Probe exit code: the kernel refused it (`EACCES`/`EPERM`).
const DENIED: i32 = 13;
/// Probe exit code: the target does not exist in the sandbox's world (a
/// path bubblewrap did not mount, a port in another network namespace).
const UNREACHABLE: i32 = 2;
/// Probe exit code: it failed for another reason (a broken test).
const OTHER_ERROR: i32 = 1;
/// The probe's own test name, to run only it.
const PROBE_TEST: &str = "probe";

/// Not a test of its own: when [`PROBE_ENV`] is set, this process is the
/// sandboxed plugin and performs one action.
#[test]
fn probe() {
    use std::io::ErrorKind;

    let Ok(action) = std::env::var(PROBE_ENV) else {
        return;
    };
    let (kind, arg) = action.split_once(':').expect("kind:arg");
    let result = match kind {
        "noop" => Ok(()),
        "read" => std::fs::read(arg).map(drop),
        "write" => std::fs::write(arg, b"x"),
        "exec" => Command::new(arg).status().map(drop),
        "connect" => {
            std::net::TcpStream::connect(("127.0.0.1", arg.parse::<u16>().unwrap())).map(drop)
        }
        "unix" => std::os::unix::net::UnixStream::connect(arg).map(drop),
        _ => panic!("unknown probe {kind}"),
    };
    let code = match result {
        Ok(()) => ALLOWED,
        // Landlock refuses with EACCES/EPERM; bubblewrap's read-only
        // mounts with EROFS.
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
        Err(err) => {
            eprintln!("probe {action}: {err}");
            OTHER_ERROR
        }
    };
    std::process::exit(code);
}

/// The probe could not do what it tried, whichever layer stopped it.
fn blocked(code: i32) -> bool {
    code == DENIED || code == UNREACHABLE
}

/// bubblewrap, when installed. On GitHub Actions it must be (the CI
/// installs it), so a missing one fails instead of skipping.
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

/// The launchers to test: the trampoline alone, and inside bubblewrap
/// when it is installed.
fn launchers() -> Vec<SandboxLauncher> {
    let trampoline = PathBuf::from(env!("CARGO_BIN_EXE_ruvi"));
    let mut all = vec![SandboxLauncher {
        trampoline: trampoline.clone(),
        ..SandboxLauncher::default()
    }];
    match bubblewrap() {
        Some(_) => all.push(SandboxLauncher::new(
            trampoline,
            std::env::var_os("PATH").as_deref(),
        )),
        None => eprintln!("bubblewrap not installed: testing Landlock alone"),
    }
    all
}

/// The bubblewrap launcher, or `None` (skip) when it is not installed.
fn layered() -> Option<SandboxLauncher> {
    launchers().into_iter().find(|l| l.bubblewrap.is_some())
}

/// The kernel's Landlock ABI as the trampoline reports it, or `None` (skip)
/// when this machine has no Landlock.
fn landlock_abi() -> Option<u32> {
    let out = World::new().run(&[], "noop:");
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

/// Without grants the plugin cannot read or write the project or anything
/// else of the user's, but can use its own data directory.
#[test]
fn files_outside_the_policy_are_denied() {
    if !needs::available(&[Need::NestedSandbox]) {
        return;
    }
    if landlock_abi().is_none() {
        return;
    }
    for l in &launchers() {
        let w = World::new();
        let project_file = path(&w.project.join("file.txt"));
        let secret = path(&w.outside.join("secret"));
        assert!(blocked(w.verdict(l, &[], &format!("read:{project_file}"))));
        assert!(blocked(w.verdict(l, &[], &format!("read:{secret}"))));
        let project_new = path(&w.project.join("new"));
        assert!(blocked(w.verdict(l, &[], &format!("write:{project_new}"))));
        let outside_new = path(&w.outside.join("new"));
        assert!(blocked(w.verdict(l, &[], &format!("write:{outside_new}"))));
        let state = path(&w.data.join("state"));
        assert_eq!(w.verdict(l, &[], &format!("write:{state}")), ALLOWED);
    }
}

/// Ruvi runs the files of a plugin's service outside the sandbox, so no
/// capability lets a plugin change them or add others.
#[test]
fn no_grant_writes_to_the_services() {
    if !needs::available(&[Need::NestedSandbox]) {
        return;
    }
    if landlock_abi().is_none() {
        return;
    }
    for l in &launchers() {
        let w = World::new();
        let plugins = w.data.with_file_name("plugins");
        let dir = service_dir(&plugins, "demo");
        std::fs::create_dir_all(&dir).expect("mkdir");
        let program = dir.join("daemon");
        std::fs::write(&program, "daemon").expect("write");
        for file in [&program, &dir.join("new")] {
            let action = format!("write:{}", path(file));
            assert!(blocked(w.verdict(l, &Capability::ALL, &action)));
        }
        assert_eq!(std::fs::read_to_string(&program).expect("read"), "daemon");
        assert!(!dir.join("new").exists());
    }
}

/// `project-read` opens the project for reading only; `project-write`
/// for writing too; neither opens anything outside the project.
#[test]
fn project_grants() {
    if !needs::available(&[Need::NestedSandbox]) {
        return;
    }
    if landlock_abi().is_none() {
        return;
    }
    for l in &launchers() {
        let w = World::new();
        let read = [Capability::ProjectRead];
        let write = [Capability::ProjectWrite];
        let project_file = path(&w.project.join("file.txt"));
        let new_file = path(&w.project.join("new"));
        assert_eq!(
            w.verdict(l, &read, &format!("read:{project_file}")),
            ALLOWED
        );
        assert!(blocked(w.verdict(l, &read, &format!("write:{new_file}"))));
        assert_eq!(w.verdict(l, &write, &format!("write:{new_file}")), ALLOWED);
        let secret = path(&w.outside.join("secret"));
        assert!(blocked(w.verdict(l, &write, &format!("read:{secret}"))));
    }
}

/// Other programs run only with `exec`.
#[test]
fn exec_grant() {
    if !needs::available(&[Need::NestedSandbox]) {
        return;
    }
    if landlock_abi().is_none() {
        return;
    }
    let program = find_program("true", Path::new("/"), std::env::var_os("PATH").as_deref())
        .expect("`true` on PATH");
    let action = format!("exec:{}", path(&program));
    for l in &launchers() {
        let w = World::new();
        assert!(blocked(w.verdict(l, &[], &action)));
        assert_eq!(w.verdict(l, &[Capability::Exec], &action), ALLOWED);
    }
}

/// The probe `action` with no sandbox, to show that it can work.
fn verdict_outside(action: &str) -> Option<i32> {
    let me = std::env::current_exe().expect("test binary");
    let mut probe = Command::new(me);
    probe.args([PROBE_TEST, "--exact"]).env(PROBE_ENV, action);
    probe.output().expect("run the probe").status.code()
}

/// No grant opens TCP: Landlock blocks it on kernels that can,
/// bubblewrap's network namespace always does.
#[test]
fn tcp_is_blocked() {
    if !needs::available(&[Need::LocalTcp, Need::NestedSandbox]) {
        return;
    }
    let Some(abi) = landlock_abi() else { return };
    let listener = TcpListener::bind("127.0.0.1:0").expect("listen");
    let port = listener.local_addr().expect("addr").port();
    let action = format!("connect:{port}");
    for l in &launchers() {
        if l.bubblewrap.is_none() && abi < NETWORK_MIN_LANDLOCK_ABI {
            eprintln!("skipped: Landlock ABI {abi} cannot block TCP");
            continue;
        }
        let w = World::new();
        assert!(blocked(w.verdict(l, &Capability::ALL, &action)));
    }
    assert_eq!(verdict_outside(&action), Some(ALLOWED));
}

/// Unix sockets outside the policy do not exist inside bubblewrap, so a
/// plugin cannot reach the D-Bus session bus or the ssh agent (Landlock
/// does not cover connecting to them). A socket inside the plugin's own
/// data directory still works, which shows the probe itself is sound.
#[test]
fn unix_sockets_outside_are_unreachable() {
    if !needs::available(&[Need::UnixSocket, Need::NestedSandbox]) {
        return;
    }
    if landlock_abi().is_none() {
        return;
    }
    let Some(l) = layered() else { return };
    let w = World::new();
    let outside = w.outside.join("agent.sock");
    let _outside = UnixListener::bind(&outside).expect("bind outside");
    let own = w.data.join("own.sock");
    let _own = UnixListener::bind(&own).expect("bind own");
    let all = [
        Capability::ProjectWrite,
        Capability::Exec,
        Capability::ListenLocal,
    ];
    assert!(blocked(w.verdict(
        &l,
        &all,
        &format!("unix:{}", path(&outside))
    )));
    assert_eq!(w.verdict(&l, &[], &format!("unix:{}", path(&own))), ALLOWED);
}

/// With `project-write` the project is writable but its `.git` is not, so
/// a plugin cannot plant hooks or config that git would run later outside
/// the sandbox.
#[test]
fn git_dir_stays_read_only() {
    if !needs::available(&[Need::NestedSandbox]) {
        return;
    }
    if landlock_abi().is_none() {
        return;
    }
    let Some(l) = layered() else { return };
    let w = World::new();
    let hooks = w.project.join(".git").join("hooks");
    std::fs::create_dir_all(&hooks).expect("mkdir");
    std::fs::write(w.project.join(".git").join("config"), b"").expect("write");
    let write = [Capability::ProjectWrite];
    let hook = path(&hooks.join("pre-commit"));
    let config = path(&w.project.join(".git").join("config"));
    assert_eq!(w.verdict(&l, &write, &format!("write:{hook}")), DENIED);
    assert_eq!(w.verdict(&l, &write, &format!("write:{config}")), DENIED);
    let file = path(&w.project.join("file.txt"));
    assert_eq!(w.verdict(&l, &write, &format!("write:{file}")), ALLOWED);
}

/// Bad trampoline arguments stop before anything runs, with an error line
/// Ruvi can show.
#[test]
fn bad_arguments_fail_closed() {
    let out = Command::new(env!("CARGO_BIN_EXE_ruvi"))
        .args([SANDBOX_EXEC_FLAG, "--bogus", "--", "true"])
        .output()
        .expect("run trampoline");
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        matches!(
            SandboxReport::parse_line(stderr.lines().next().unwrap_or("")),
            Some(ReportLine::Error(_))
        ),
        "{stderr}"
    );
}

/// A minimal plugin in `sh`: answers `initialize`, `command/run` (with
/// whether it could read `$1`) and `shutdown`.
const SH_PLUGIN: &str = r#"
send() { printf 'Content-Length: %d\r\n\r\n%s' "${#1}" "$1"; }
while true; do
  len=0
  while IFS= read -r line; do
    line=$(printf '%s' "$line" | tr -d '\r')
    [ -z "$line" ] && break
    case "$line" in Content-Length:*) len=${line#*: } ;; esac
  done
  [ "$len" -gt 0 ] || exit 0
  MSG=$(head -c "$len")
  id=$(printf '%s' "$MSG" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$MSG" in
    *'"method":"initialize"'*)
      send "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"protocolVersion\":1}}" ;;
    *'"method":"command/run"'*)
      if cat "$1" >/dev/null 2>&1; then seen=read; else seen=denied; fi
      send "{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{\"code\":-32000,\"message\":\"secret $seen env [${CARGO_PKG_NAME:-}]\"}}" ;;
    *'"method":"shutdown"'*)
      send "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":null}" ;;
    *'"method":"exit"'*) exit 0 ;;
  esac
done
"#;

/// The whole path a real plugin takes: the plugin host starts a shell
/// plugin through the real trampoline, the handshake works inside the
/// sandbox (the policy gives a real plugin what it needs), and the plugin
/// still cannot read a file outside it nor see Ruvi's environment (here
/// `CARGO_PKG_NAME`, which `cargo test` sets, stands in for an API key).
#[test]
fn a_real_plugin_runs_inside_the_sandbox() {
    if !needs::available(&[Need::NestedSandbox]) {
        return;
    }
    if landlock_abi().is_none() {
        return;
    }
    for launcher in launchers() {
        let layered = launcher.bubblewrap.is_some();
        let message = run_sh_plugin(launcher);
        assert!(message.contains("secret denied"), "{message}");
        assert!(
            std::env::var_os("CARGO_PKG_NAME").is_some(),
            "cargo test sets CARGO_PKG_NAME"
        );
        assert!(
            message.contains("env []"),
            "environment leaked (bubblewrap: {layered}): {message}"
        );
    }
}

/// Starts [`SH_PLUGIN`] through the plugin host with `launcher`, runs its
/// command and returns the plugin's answer.
fn run_sh_plugin(launcher: SandboxLauncher) -> String {
    use std::sync::Arc;
    use std::time::Instant;

    use ruvi_protocols::plugin::CommandRunParams;
    use ruvi_protocols::plugin_host::{HostEvent, HostOptions, Launch, PluginDef, PluginHost};

    /// How long the plugin may take to answer.
    const ANSWER_TIMEOUT: Duration = Duration::from_secs(10);
    /// Pause between polls of the host.
    const POLL_INTERVAL: Duration = Duration::from_millis(10);

    let w = World::new();
    let source = w.data.parent().expect("dir").join("source");
    std::fs::create_dir(&source).expect("mkdir");
    std::fs::write(source.join("run.sh"), SH_PLUGIN).expect("write");
    let secret = path(&w.outside.join("secret"));
    let mut host = PluginHost::new(HostOptions::default(), Arc::new(|| {}));
    host.register(PluginDef {
        launch: Launch {
            name: "demo".to_owned(),
            command: vec!["sh".into(), "run.sh".into(), secret],
            cwd: source,
            data_dir: w.data.clone(),
            root: Some(ProjectRoot::new(&w.project)),
            // A shell plugin runs `sed`, `tr` and `head`.
            granted: vec![Capability::Exec],
            sandbox: Some(launcher),
            ..Launch::default()
        },
        activation_events: std::collections::BTreeSet::default(),
        missing: Vec::new(),
    });
    host.run_command(
        "demo",
        CommandRunParams {
            name: "Demo".to_owned(),
            args: String::new(),
            range: None,
        },
    );
    let deadline = Instant::now() + ANSWER_TIMEOUT;
    let mut result = None;
    while result.is_none() && Instant::now() < deadline {
        for event in host.poll() {
            if let HostEvent::CommandFinished { result: r, .. } = event {
                result = Some(r);
            }
        }
        std::thread::sleep(POLL_INTERVAL);
    }
    host.shutdown();
    result
        .expect("the plugin answered")
        .expect_err("the fixture answers an error")
}
