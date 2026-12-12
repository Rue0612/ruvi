//! End-to-end tests of the Linux plugin sandbox (`ruvi --sandbox-exec`).
//!
//! Each test runs the real trampoline with the real plugin policy
//! (`PluginSandbox::policy`), and the sandboxed "plugin" is this very test
//! binary re-run as a probe: it tries one thing (read, write, run a program,
//! connect) and says through its exit code whether the kernel allowed it.
//! This proves that what the policy leaves out is really denied, not only
//! that the policy lists the right paths.
//!
//! Without Landlock in the kernel the tests are skipped, except on GitHub
//! Actions, where the runner kernel has it and a skip would hide a bug.
#![cfg(target_os = "linux")]

use std::ffi::OsString;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use ruvi_core::plugin_api::Capability;
use ruvi_core::sandbox::{
    NETWORK_MIN_LANDLOCK_ABI, PluginSandbox, ReportLine, SANDBOX_EXEC_FLAG, SandboxReport,
};

/// Environment variable that turns this test binary into the probe.
const PROBE_ENV: &str = "RUVI_SANDBOX_PROBE";
/// Probe exit code: the action worked.
const ALLOWED: i32 = 0;
/// Probe exit code: the kernel refused it (`EACCES`/`EPERM`).
const DENIED: i32 = 13;
/// Probe exit code: it failed for another reason (a broken test).
const OTHER_ERROR: i32 = 1;
/// The probe's own test name, to run only it.
const PROBE_TEST: &str = "probe";

/// Not a test of its own: when [`PROBE_ENV`] is set, this process is the
/// sandboxed plugin and performs one action.
#[test]
fn probe() {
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
        _ => panic!("unknown probe {kind}"),
    };
    let code = match result {
        Ok(()) => ALLOWED,
        Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => DENIED,
        Err(err) => {
            eprintln!("probe {action}: {err}");
            OTHER_ERROR
        }
    };
    std::process::exit(code);
}

/// A sandboxed plugin's world: its source directory (this binary's), data
/// directory, and a project with one file.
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
        std::fs::write(outside.join("secret"), b"secret").expect("write");
        Self {
            _dir: dir,
            data,
            project,
            outside,
        }
    }

    /// Runs the probe `action` as a plugin with `granted`.
    fn run(&self, granted: &[Capability], action: &str) -> Output {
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
        let mut args: Vec<OsString> = vec![SANDBOX_EXEC_FLAG.into()];
        args.extend(policy.to_args());
        args.extend([me.into_os_string(), PROBE_TEST.into(), "--exact".into()]);
        Command::new(env!("CARGO_BIN_EXE_ruvi"))
            .args(args)
            .env(PROBE_ENV, action)
            .output()
            .expect("run trampoline")
    }

    /// The probe's verdict, after checking the trampoline reported.
    fn verdict(&self, granted: &[Capability], action: &str) -> i32 {
        let out = self.run(granted, action);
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
    if landlock_abi().is_none() {
        return;
    }
    let w = World::new();
    let project_file = path(&w.project.join("file.txt"));
    let secret = path(&w.outside.join("secret"));
    assert_eq!(w.verdict(&[], &format!("read:{project_file}")), DENIED);
    assert_eq!(w.verdict(&[], &format!("read:{secret}")), DENIED);
    assert_eq!(
        w.verdict(&[], &format!("write:{}", path(&w.project.join("new")))),
        DENIED
    );
    assert_eq!(
        w.verdict(&[], &format!("write:{}", path(&w.outside.join("new")))),
        DENIED
    );
    assert_eq!(
        w.verdict(&[], &format!("write:{}", path(&w.data.join("state")))),
        ALLOWED
    );
}

/// `project-read` opens the project for reading only; `project-write`
/// for writing too; neither opens anything outside the project.
#[test]
fn project_grants() {
    if landlock_abi().is_none() {
        return;
    }
    let w = World::new();
    let read = [Capability::ProjectRead];
    let write = [Capability::ProjectWrite];
    let project_file = path(&w.project.join("file.txt"));
    let new_file = path(&w.project.join("new"));
    assert_eq!(w.verdict(&read, &format!("read:{project_file}")), ALLOWED);
    assert_eq!(w.verdict(&read, &format!("write:{new_file}")), DENIED);
    assert_eq!(w.verdict(&write, &format!("write:{new_file}")), ALLOWED);
    let secret = path(&w.outside.join("secret"));
    assert_eq!(w.verdict(&write, &format!("read:{secret}")), DENIED);
}

/// Other programs run only with `exec`.
#[test]
fn exec_grant() {
    if landlock_abi().is_none() {
        return;
    }
    let w = World::new();
    let program = ruvi_core::sandbox::find_program(
        "true",
        Path::new("/"),
        std::env::var_os("PATH").as_deref(),
    )
    .expect("`true` on PATH");
    let action = format!("exec:{}", path(&program));
    assert_eq!(w.verdict(&[], &action), DENIED);
    assert_eq!(w.verdict(&[Capability::Exec], &action), ALLOWED);
}

/// TCP connections need `network` (on kernels that can block them).
#[test]
fn network_grant() {
    let Some(abi) = landlock_abi() else { return };
    if abi < NETWORK_MIN_LANDLOCK_ABI {
        eprintln!("skipped: Landlock ABI {abi} cannot block TCP");
        return;
    }
    let listener = TcpListener::bind("127.0.0.1:0").expect("listen");
    let port = listener.local_addr().expect("addr").port();
    let w = World::new();
    let action = format!("connect:{port}");
    assert_eq!(w.verdict(&[], &action), DENIED);
    assert_eq!(w.verdict(&[Capability::Network], &action), ALLOWED);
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
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use ruvi_protocols::plugin::CommandRunParams;
    use ruvi_protocols::plugin_host::{HostEvent, HostOptions, Launch, PluginDef, PluginHost};

    if landlock_abi().is_none() {
        return;
    }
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
            root: Some(w.project.clone()),
            // A shell plugin runs `sed`, `tr` and `head`.
            granted: vec![Capability::Exec],
            sandbox: Some(PathBuf::from(env!("CARGO_BIN_EXE_ruvi"))),
            env: Vec::new(),
        },
        activation_events: Default::default(),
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
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut result = None;
    while result.is_none() && Instant::now() < deadline {
        for event in host.poll() {
            if let HostEvent::CommandFinished { result: r, .. } = event {
                result = Some(r);
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    host.shutdown();
    let message = result
        .expect("the plugin answered")
        .expect_err("the fixture answers an error");
    assert!(message.contains("secret denied"), "{message}");
    assert!(
        std::env::var_os("CARGO_PKG_NAME").is_some(),
        "cargo test sets CARGO_PKG_NAME"
    );
    assert!(message.contains("env []"), "environment leaked: {message}");
}
