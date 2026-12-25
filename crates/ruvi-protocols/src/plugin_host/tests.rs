//! End-to-end tests with a tiny plugin written in `sh`.
//!
//! The script speaks the `Content-Length` framing with `printf`, `read` and
//! `head -c`, so the tests start a real process without a test binary.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::*;
use crate::plugin::{Capability, CommandRunParams};
use ruvi_core::sandbox::SandboxLauncher;

/// The fixture plugin. `$1` picks the behaviour.
const SCRIPT: &str = r#"
send() { printf 'Content-Length: %d\r\n\r\n%s' "${#1}" "$1"; }
read_msg() {
  len=0
  while IFS= read -r line; do
    line=$(printf '%s' "$line" | tr -d '\r')
    [ -z "$line" ] && break
    case "$line" in Content-Length:*) len=${line#*: } ;; esac
  done
  [ "$len" -gt 0 ] || exit 0
  MSG=$(head -c "$len")
}
id_of() { printf '%s' "$MSG" | sed -n 's/.*"id":\([0-9]*\).*/\1/p'; }
mode=$1
[ "$mode" = die ] && exit 1
while true; do
  read_msg
  case "$MSG" in
    *'"method":"initialize"'*)
      [ "$mode" = hang ] && sleep 30
      version=1; [ "$mode" = oldproto ] && version=99
      send "{\"jsonrpc\":\"2.0\",\"id\":$(id_of),\"result\":{\"protocolVersion\":$version,\"subscribe\":[\"BufWritePost\"]}}" ;;
    *'"method":"command/run"'*)
      [ "$mode" = crash ] && exit 1
      if [ "$mode" = env ]; then
        send "{\"jsonrpc\":\"2.0\",\"id\":$(id_of),\"error\":{\"code\":-32000,\"message\":\"withheld [${CARGO_PKG_NAME:-}] passed [${CARGO_MANIFEST_DIR:-}] path [${PATH:+set}]\"}}"
        continue
      fi
      send '{"jsonrpc":"2.0","method":"log","params":{"level":"info","message":"hello"}}'
      send '{"jsonrpc":"2.0","id":7,"method":"ui/notify","params":{"message":"hi"}}'
      send '{"jsonrpc":"2.0","id":8,"method":"editor/edit","params":{}}'
      send '{"jsonrpc":"2.0","id":9,"method":"nope/nothing","params":{}}'
      send "{\"jsonrpc\":\"2.0\",\"id\":$(id_of),\"result\":null}" ;;
    *'"method":"editor/event"'*)
      send '{"jsonrpc":"2.0","id":10,"method":"ui/notify","params":{"message":"event seen"}}' ;;
    *'"method":"shutdown"'*)
      send "{\"jsonrpc\":\"2.0\",\"id\":$(id_of),\"result\":null}" ;;
    *'"method":"exit"'*) exit 0 ;;
  esac
done
"#;

fn fast_options() -> HostOptions {
    HostOptions {
        restart: RestartPolicy {
            max_restarts: 2,
            window: Duration::from_secs(60),
            backoff_initial: Duration::from_millis(100),
            backoff_max: Duration::from_millis(400),
        },
        startup_timeout: Duration::from_secs(5),
        shutdown_timeout: Duration::from_secs(2),
        request_timeout: Duration::from_secs(5),
        ..HostOptions::default()
    }
}

fn def(name: &str, mode: &str, granted: &[Capability]) -> PluginDef {
    let dir = std::env::temp_dir().join(format!("ruvi-plugin-host-test-{}", std::process::id()));
    PluginDef {
        launch: Launch {
            name: name.to_owned(),
            command: ["sh", "-c", SCRIPT, "plugin", mode]
                .map(str::to_owned)
                .to_vec(),
            cwd: std::env::temp_dir(),
            data_dir: dir.join(name),
            granted: granted.to_vec(),
            ..Launch::default()
        },
        activation_events: BTreeSet::new(),
        missing: Vec::new(),
    }
}

fn host() -> (PluginHost, Arc<AtomicUsize>) {
    let wakes = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&wakes);
    let host = PluginHost::new(
        fast_options(),
        Arc::new(move || {
            counter.fetch_add(1, Ordering::SeqCst);
        }),
    );
    (host, wakes)
}

fn cmd(name: &str) -> CommandRunParams {
    CommandRunParams {
        name: name.to_owned(),
        args: String::new(),
        range: None,
    }
}

/// Polls until `want` accepts an event, collecting everything seen.
fn wait_for(
    host: &mut PluginHost,
    seen: &mut Vec<HostEvent>,
    want: impl Fn(&HostEvent) -> bool,
) -> bool {
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        seen.extend(host.poll());
        if seen.iter().any(&want) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    false
}

fn finished(plugin: &'static str) -> impl Fn(&HostEvent) -> bool {
    move |e| matches!(e, HostEvent::CommandFinished { plugin: p, .. } if p == plugin)
}

fn state(host: &PluginHost, name: &str) -> PluginState {
    host.status()[name].state
}

#[test]
fn nothing_starts_until_a_plugin_is_used() {
    let (mut host, _) = host();
    host.register(def("a", "echo", &[]));
    assert!(!host.is_running(), "registering must not start a thread");
    assert_eq!(state(&host, "a"), PluginState::Idle);
    // No plugin wants this event: still nothing starts.
    host.emit("BufWritePost", json!({}));
    assert!(!host.is_running());
    host.shutdown();
}

#[test]
fn a_command_starts_the_plugin_and_runs() {
    let (mut host, wakes) = host();
    host.register(def("a", "echo", &[]));
    host.run_command("a", cmd("Hello"));
    let mut seen = Vec::new();
    assert!(wait_for(&mut host, &mut seen, finished("a")));
    assert!(seen.iter().any(|e| matches!(
        e,
        HostEvent::CommandFinished { result: Ok(()), command, .. } if command == "Hello"
    )));
    assert_eq!(state(&host, "a"), PluginState::Running);
    assert!(wakes.load(Ordering::SeqCst) > 0, "the editor loop is woken");
    host.shutdown();
}

#[test]
fn calls_need_the_right_permission() {
    let (mut host, _) = host();
    host.register(def("a", "echo", &[Capability::Ui]));
    host.run_command("a", cmd("Hello"));
    let mut seen = Vec::new();
    assert!(wait_for(&mut host, &mut seen, finished("a")));
    let calls: Vec<&HostCall> = seen
        .iter()
        .filter_map(|e| match e {
            HostEvent::Call(c) => Some(c),
            _ => None,
        })
        .collect();
    // `ui/notify` is granted and reaches the editor thread; `editor/edit`
    // (not granted) and `nope/nothing` (unknown) are answered by the host.
    assert_eq!(calls.len(), 1, "{calls:?}");
    assert_eq!(calls[0].method, "ui/notify");
    assert_eq!(calls[0].params, json!({ "message": "hi" }));
    assert_eq!(calls[0].plugin, "a");
    host.shutdown();
}

#[test]
fn subscribed_events_reach_the_plugin_and_others_do_not() {
    let (mut host, _) = host();
    host.register(def("a", "echo", &[Capability::EditorRead, Capability::Ui]));
    host.run_command("a", cmd("Hello"));
    let mut seen = Vec::new();
    assert!(wait_for(&mut host, &mut seen, finished("a")));
    assert!(host.wants_event("BufWritePost"));
    assert!(!host.wants_event("InsertEnter"));
    seen.clear();
    host.emit("InsertEnter", json!({ "event": "InsertEnter" }));
    host.emit("BufWritePost", json!({ "event": "BufWritePost" }));
    // The fixture answers an `editor/event` with a `ui/notify` call.
    assert!(wait_for(&mut host, &mut seen, |e| matches!(
        e,
        HostEvent::Call(c) if c.params == json!({ "message": "event seen" })
    )));
    let calls = seen
        .iter()
        .filter(|e| matches!(e, HostEvent::Call(_)))
        .count();
    assert_eq!(calls, 1, "only the subscribed event was delivered");
    host.shutdown();
}

#[test]
fn a_call_is_answered_to_the_plugin() {
    // The editor thread's answer travels back; an unanswered call does not
    // block the plugin's other work (the command below still finishes).
    let (mut host, _) = host();
    host.register(def("a", "echo", &[Capability::Ui]));
    host.run_command("a", cmd("Hello"));
    let mut seen = Vec::new();
    assert!(wait_for(&mut host, &mut seen, finished("a")));
    for event in seen {
        if let HostEvent::Call(call) = event {
            call.respond(Ok(Value::Null));
        }
    }
    host.run_command("a", cmd("Again"));
    let mut more = Vec::new();
    assert!(wait_for(&mut host, &mut more, |e| matches!(
        e,
        HostEvent::CommandFinished { command, .. } if command == "Again"
    )));
    host.shutdown();
}

#[test]
fn subscribing_needs_editor_read() {
    let (mut host, _) = host();
    host.register(def("a", "echo", &[]));
    host.run_command("a", cmd("Hello"));
    let mut seen = Vec::new();
    assert!(wait_for(&mut host, &mut seen, finished("a")));
    assert!(!host.wants_event("BufWritePost"));
    host.shutdown();
}

#[test]
fn an_activation_event_starts_the_plugin() {
    let (mut host, _) = host();
    let mut d = def("a", "echo", &[]);
    d.activation_events.insert("BufReadPost".to_owned());
    host.register(d);
    assert!(host.wants_event("BufReadPost"));
    host.emit("BufReadPost", json!({ "event": "BufReadPost" }));
    let deadline = Instant::now() + Duration::from_secs(10);
    while state(&host, "a") != PluginState::Running && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(state(&host, "a"), PluginState::Running);
    host.shutdown();
}

/// A plugin does not inherit Ruvi's environment: a variable it was not given
/// (here `CARGO_PKG_NAME`, standing in for an API key, which `cargo test`
/// sets in this process) is not visible, one listed in `env` is, and the
/// basics (`PATH`) still are.
#[test]
fn a_plugin_sees_only_the_allowed_environment() {
    let withheld = std::env::var("CARGO_PKG_NAME").expect("cargo test sets CARGO_PKG_NAME");
    let passed = std::env::var("CARGO_MANIFEST_DIR").expect("cargo test sets CARGO_MANIFEST_DIR");
    let (mut host, _) = host();
    let mut plugin = def("a", "env", &[]);
    plugin.launch.env = vec!["CARGO_MANIFEST_DIR".to_owned()];
    host.register(plugin);
    host.run_command("a", cmd("Hello"));
    let mut seen = Vec::new();
    assert!(wait_for(&mut host, &mut seen, finished("a")));
    host.shutdown();
    let message = seen
        .iter()
        .find_map(|e| match e {
            HostEvent::CommandFinished { result: Err(m), .. } => Some(m.clone()),
            _ => None,
        })
        .expect("the fixture answers with what it saw");
    assert!(
        message.contains("withheld []"),
        "{withheld} leaked: {message}"
    );
    assert!(message.contains(&format!("passed [{passed}]")), "{message}");
    assert!(message.contains("path [set]"), "{message}");
}

#[test]
fn a_plugin_that_cannot_start_is_reported_and_backs_off() {
    let (mut host, _) = host();
    host.register(def("a", "die", &[]));
    host.run_command("a", cmd("Hello"));
    let mut seen = Vec::new();
    assert!(wait_for(&mut host, &mut seen, finished("a")));
    assert!(seen.iter().any(|e| matches!(
        e,
        HostEvent::CommandFinished { result: Err(m), .. } if m.contains("could not start")
    )));
    assert!(matches!(state(&host, "a"), PluginState::Backoff { .. }));
    assert_eq!(host.status()["a"].crashes, 1);

    // Used again at once: refused without another start.
    host.run_command("a", cmd("Hello"));
    let mut again = Vec::new();
    assert!(wait_for(&mut host, &mut again, finished("a")));
    assert!(again.iter().any(|e| matches!(
        e,
        HostEvent::CommandFinished { result: Err(m), .. } if m.contains("try again in")
    )));
    assert_eq!(host.status()["a"].crashes, 1, "no second start attempt");
    host.shutdown();
}

#[test]
fn a_crashed_plugin_restarts_on_next_use() {
    let (mut host, _) = host();
    host.register(def("a", "crash", &[]));
    host.run_command("a", cmd("Boom"));
    let mut seen = Vec::new();
    assert!(wait_for(&mut host, &mut seen, finished("a")));
    // The process died while running the command: that is a crash.
    let deadline = Instant::now() + Duration::from_secs(10);
    while host.status()["a"].crashes == 0 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(host.status()["a"].crashes, 1);
    assert!(matches!(state(&host, "a"), PluginState::Backoff { .. }));

    std::thread::sleep(Duration::from_millis(150)); // backoff_initial is 100 ms
    host.run_command("a", cmd("Boom"));
    let deadline = Instant::now() + Duration::from_secs(10);
    while host.status()["a"].crashes < 2 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(host.status()["a"].crashes, 2, "it was started again");
    host.shutdown();
}

#[test]
fn repeated_crashes_quarantine_the_plugin_until_reset() {
    let (mut host, _) = host();
    host.register(def("a", "die", &[]));
    let mut seen = Vec::new();
    for _ in 0..3 {
        host.run_command("a", cmd("Hello"));
        let before = seen.len();
        assert!(wait_for(&mut host, &mut seen, |e| matches!(
            e,
            HostEvent::CommandFinished { .. }
        )));
        seen.truncate(before);
        seen.clear();
        std::thread::sleep(Duration::from_millis(450)); // past backoff_max
    }
    assert_eq!(state(&host, "a"), PluginState::Quarantined);
    host.run_command("a", cmd("Hello"));
    let mut last = Vec::new();
    assert!(wait_for(&mut host, &mut last, |e| matches!(
        e,
        HostEvent::CommandFinished { result: Err(m), .. }
            if m.contains("turned off") && m.contains(":PluginRestart a")
    )));

    host.reset("a");
    let deadline = Instant::now() + Duration::from_secs(10);
    while state(&host, "a") != PluginState::Idle && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(state(&host, "a"), PluginState::Idle);
    assert_eq!(host.status()["a"].crashes, 0);
    host.shutdown();
}

#[test]
fn a_plugin_with_another_protocol_version_is_refused() {
    let (mut host, _) = host();
    host.register(def("a", "oldproto", &[]));
    host.run_command("a", cmd("Hello"));
    let mut seen = Vec::new();
    assert!(wait_for(&mut host, &mut seen, finished("a")));
    assert!(seen.iter().any(|e| matches!(
        e,
        HostEvent::CommandFinished { result: Err(m), .. } if m.contains("protocol 99")
    )));
    host.shutdown();
}

#[test]
fn a_plugin_that_never_answers_initialize_times_out() {
    let mut options = fast_options();
    options.startup_timeout = Duration::from_millis(300);
    let mut host = PluginHost::new(options, Arc::new(|| {}));
    host.register(def("a", "hang", &[]));
    host.run_command("a", cmd("Hello"));
    let mut seen = Vec::new();
    assert!(wait_for(&mut host, &mut seen, finished("a")));
    assert!(seen.iter().any(|e| matches!(
        e,
        HostEvent::CommandFinished { result: Err(m), .. } if m.contains("initialize")
    )));
    host.shutdown();
}

#[test]
fn missing_permissions_are_reported_once() {
    let (mut host, _) = host();
    let mut d = def("a", "echo", &[]);
    d.missing = vec![Capability::Ui, Capability::Exec];
    host.register(d);
    host.run_command("a", cmd("One"));
    let mut seen = Vec::new();
    assert!(wait_for(&mut host, &mut seen, finished("a")));
    host.run_command("a", cmd("Two"));
    assert!(wait_for(&mut host, &mut seen, |e| matches!(
        e,
        HostEvent::CommandFinished { command, .. } if command == "Two"
    )));
    let notices: Vec<&String> = seen
        .iter()
        .filter_map(|e| match e {
            HostEvent::Notice { message, .. } => Some(message),
            _ => None,
        })
        .collect();
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert!(notices[0].contains("\"ui\", \"exec\""));
    assert!(notices[0].contains("[plugin.a]"), "{}", notices[0]);
    assert!(!notices[0].contains("[plugin.<name>]"), "{}", notices[0]);
    host.shutdown();
}

#[test]
fn an_unknown_plugin_is_an_error_not_a_hang() {
    let (mut host, _) = host();
    host.run_command("ghost", cmd("Hello"));
    let mut seen = Vec::new();
    assert!(wait_for(&mut host, &mut seen, finished("ghost")));
    host.shutdown();
}

#[test]
fn shutdown_stops_the_plugins_and_is_repeatable() {
    let (mut host, _) = host();
    host.register(def("a", "echo", &[]));
    host.run_command("a", cmd("Hello"));
    let mut seen = Vec::new();
    assert!(wait_for(&mut host, &mut seen, finished("a")));
    let started = Instant::now();
    host.shutdown();
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "a polite plugin exits at once"
    );
    host.shutdown();
    assert!(!host.is_running());
}

/// A stand-in for `ruvi --sandbox-exec`: writes `first_line` on stderr,
/// skips the rules up to `--` and runs the rest (no Landlock here; the real
/// trampoline is tested in `crates/ruvi/tests/sandbox_exec.rs`).
fn fake_trampoline(dir: &std::path::Path, first_line: &str) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join("trampoline");
    let script = format!(
        "#!/bin/sh\nprintf '%s\\n' '{first_line}' >&2\n\
         [ \"$1\" = {flag} ] || exit 2\n\
         while [ \"$1\" != -- ]; do shift; done\nshift\nexec \"$@\"\n",
        flag = ruvi_core::sandbox::SANDBOX_EXEC_FLAG,
    );
    std::fs::write(&path, script).expect("write trampoline");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    path
}

#[test]
fn a_sandboxed_plugin_runs_and_a_missing_sandbox_is_told_once() {
    // The plugin is started through the trampoline, and a kernel without
    // Landlock is reported to the user once, not on every restart.
    let dir = tempfile::tempdir().expect("tempdir");
    let report = ruvi_core::sandbox::SandboxReport { landlock_abi: 0 }.to_line();
    let mut plugin = def("a", "echo", &[]);
    plugin.launch.sandbox = Some(SandboxLauncher {
        trampoline: fake_trampoline(dir.path(), &report),
        ..SandboxLauncher::default()
    });
    let (mut host, _) = host();
    host.register(plugin);
    host.run_command("a", cmd("Hello"));
    let mut seen = Vec::new();
    assert!(wait_for(&mut host, &mut seen, finished("a")));
    let told: Vec<&String> = seen
        .iter()
        .filter_map(|e| match e {
            HostEvent::Notice { message, .. } => Some(message),
            _ => None,
        })
        .collect();
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].contains("WITHOUT a sandbox"), "{}", told[0]);
    assert_eq!(state(&host, "a"), PluginState::Running);
    host.shutdown();
}

#[test]
fn an_unsandboxed_plugin_is_told_once_across_restarts() {
    // On a system with no plugin sandbox (macOS, Windows with the opt-in),
    // the plugin runs directly and the user is told so once, not on every
    // restart (decision 0006).
    const WARNING: &str = "runs WITHOUT a sandbox: test system";
    let mut plugin = def("a", "crash", &[]);
    plugin.launch.unsandboxed_warning = Some(WARNING.to_owned());
    let (mut host, _) = host();
    host.register(plugin);
    let mut seen = Vec::new();
    for starts in 1..=2 {
        host.run_command("a", cmd("Boom"));
        assert!(wait_for(&mut host, &mut seen, finished("a")));
        let deadline = Instant::now() + Duration::from_secs(10);
        while host.status()["a"].crashes < starts && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(host.status()["a"].crashes, starts, "start {starts}");
        // backoff_initial is 100 ms.
        std::thread::sleep(Duration::from_millis(150));
        seen.extend(host.poll());
    }
    let told = seen
        .iter()
        .filter(|e| matches!(e, HostEvent::Notice { message, .. } if message.contains(WARNING)))
        .count();
    assert_eq!(told, 1, "{seen:?}");
    host.shutdown();
}

#[test]
fn a_sandboxed_start_ignores_the_unsandboxed_warning() {
    // The warning is only for a start without a sandbox: with the
    // trampoline, its own report decides what the user is told.
    let dir = tempfile::tempdir().expect("tempdir");
    let report = ruvi_core::sandbox::SandboxReport { landlock_abi: 7 }.to_line();
    let mut plugin = def("a", "echo", &[]);
    plugin.launch.sandbox = Some(SandboxLauncher {
        trampoline: fake_trampoline(dir.path(), &report),
        ..SandboxLauncher::default()
    });
    plugin.launch.unsandboxed_warning = Some("runs WITHOUT a sandbox".to_owned());
    let (mut host, _) = host();
    host.register(plugin);
    host.run_command("a", cmd("Hello"));
    let mut seen = Vec::new();
    assert!(wait_for(&mut host, &mut seen, finished("a")));
    assert!(
        !seen
            .iter()
            .any(|e| matches!(e, HostEvent::Notice { message, .. } if message.contains("WITHOUT"))),
        "{seen:?}"
    );
    host.shutdown();
}

#[test]
fn a_sandbox_error_stops_the_plugin_from_starting() {
    // When the trampoline cannot apply the rules, the plugin does not run
    // unsandboxed: the start fails with the trampoline's reason.
    let dir = tempfile::tempdir().expect("tempdir");
    let error = ruvi_core::sandbox::error_line("no rules for you");
    let mut plugin = def("a", "echo", &[]);
    plugin.launch.sandbox = Some(SandboxLauncher {
        trampoline: fake_trampoline(dir.path(), &error),
        ..SandboxLauncher::default()
    });
    let (mut host, _) = host();
    host.register(plugin);
    host.run_command("a", cmd("Hello"));
    let mut seen = Vec::new();
    assert!(
        wait_for(&mut host, &mut seen, |e| matches!(
            e,
            HostEvent::CommandFinished { result: Err(message), .. } if message.contains("no rules for you")
        )),
        "{seen:?}"
    );
    assert!(matches!(state(&host, "a"), PluginState::Backoff { .. }));
    host.shutdown();
}
