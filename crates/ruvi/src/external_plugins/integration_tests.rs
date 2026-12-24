//! End-to-end tests running shell-script external plugins through [`Externals`].

use std::sync::Arc;

use ruvi_core::packages::plugins::PluginSpec;
use ruvi_modal::{Action, DispatchOutcome, KeyPress, ModalEngine};

use super::*;

/// A plugin in `sh`: answers `initialize`, fails every command with
/// "boom", and exits on `exit`.
const FIXTURE: &str = r#"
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
while true; do
  read_msg
  case "$MSG" in
    *'"method":"initialize"'*)
      send "{\"jsonrpc\":\"2.0\",\"id\":$(id_of),\"result\":{\"protocolVersion\":1}}" ;;
    *'"method":"command/run"'*)
      args=$(printf '%s' "$MSG" | sed -n 's/.*"args":"\([^"]*\)".*/\1/p')
      send "{\"jsonrpc\":\"2.0\",\"id\":$(id_of),\"error\":{\"code\":-32000,\"message\":\"boom $args\"}}" ;;
    *'"method":"shutdown"'*)
      send "{\"jsonrpc\":\"2.0\",\"id\":$(id_of),\"result\":null}" ;;
    *'"method":"exit"'*) exit 0 ;;
  esac
done
"#;

#[test]
fn an_installed_plugin_gets_its_command_and_key_and_runs_lazily() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = XdgPaths {
        config_dir: tmp.path().join("config"),
        data_dir: tmp.path().join("data"),
        state_dir: tmp.path().join("state"),
    };
    let package = paths.plugins_dir().join("demo");
    let source = package.join("source");
    std::fs::create_dir_all(&source).unwrap();
    std::fs::write(
        package.join("installed.toml"),
        "format = 1\nname = \"demo\"\nurl = \"https://example.com/demo\"\nrev = \"0123456789012345678901234567890123456789\"\n",
    )
    .unwrap();
    std::fs::write(source.join("run.sh"), FIXTURE).unwrap();
    std::fs::write(
        source.join("ruvi-plugin.toml"),
        r#"
[plugin]
name = "demo"
version = "0.1.0"
protocol = 1

[run]
command = ["sh", "run.sh"]

[activation]
commands = [{ name = "Demo", desc = "Run the demo" }]
keys = [{ mode = "n", lhs = "<leader>jd", command = "Demo", desc = "Demo" }]
"#,
    )
    .unwrap();

    let config = RuviConfig {
        ..RuviConfig::default()
    }
    .with_plugins(vec![PluginSpec {
        name: "demo".to_owned(),
        url: "https://example.com/demo".to_owned(),
        rev: Some("0123456789012345678901234567890123456789".to_owned()),
        ..PluginSpec::default()
    }]);
    let (loaded, warnings) = Externals::load(
        &config,
        &paths,
        None,
        None,
        Arc::new(|| {}),
        Arc::new(|_| {}),
    );
    assert!(warnings.is_empty(), "{warnings:?}");
    let mut externals = loaded.expect("the plugin is installed");
    let mut modal = ModalEngine::new();
    assert_eq!(externals.bind(&mut modal), [] as [&str; 0]);
    assert!(
        !externals.host.is_running(),
        "loading and binding start nothing"
    );

    // `:Demo here` dispatches the plugin command with its arguments.
    let mut editor = ruvi_core::editor::EditorState::new();
    let ctx = ruvi_modal::ScopeContext::new(editor.active_buffer_id());
    for ch in ":Demo here".chars() {
        for action in modal.handle_key(KeyPress::char(ch), &ctx) {
            let _ = modal.execute_action(action, &mut editor);
        }
    }
    let out = modal
        .execute_action(Action::SubmitCommand, &mut editor)
        .unwrap();
    let DispatchOutcome::Custom(id) = out else {
        panic!("expected a custom command, got {out:?}");
    };
    assert_eq!(id.as_str(), "plugin.demo.Demo");
    assert!(externals.run_command(&id, modal.take_custom_args()));

    // The plugin answers with an error: it reaches the command line.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let mut messages = Vec::new();
    while messages.is_empty() && std::time::Instant::now() < deadline {
        messages = externals.poll(&mut editor, &modal).messages;
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(
        messages
            .iter()
            .any(|m| m.contains("boom") && m.contains("here")),
        "{messages:?}"
    );
    externals.shutdown();
}

/// A plugin whose `:Edit <buffer> <version>` inserts `hi` at the start of
/// the buffer through `editor/edit`, then reports the answer it got as a
/// command error so the test can read it on the command line.
const EDIT_FIXTURE: &str = r#"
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
while true; do
  read_msg
  case "$MSG" in
    *'"method":"initialize"'*)
      send "{\"jsonrpc\":\"2.0\",\"id\":$(id_of),\"result\":{\"protocolVersion\":1}}" ;;
    *'"method":"command/run"'*)
      run=$(id_of)
      set -- $(printf '%s' "$MSG" | sed -n 's/.*"args":"\([^"]*\)".*/\1/p')
      send "{\"jsonrpc\":\"2.0\",\"id\":7,\"method\":\"editor/edit\",\"params\":{\"buffer\":$1,\"version\":$2,\"edits\":[{\"start\":{\"line\":0,\"col\":0},\"end\":{\"line\":0,\"col\":0},\"text\":\"hi \"}]}}"
      read_msg
      reply=$(printf '%s' "$MSG" | tr -d '"')
      send "{\"jsonrpc\":\"2.0\",\"id\":$run,\"error\":{\"code\":-32000,\"message\":\"answer $reply\"}}" ;;
    *'"method":"shutdown"'*)
      send "{\"jsonrpc\":\"2.0\",\"id\":$(id_of),\"result\":null}" ;;
    *'"method":"exit"'*) exit 0 ;;
  esac
done
"#;

/// Like `EDIT_FIXTURE`, but writes `hi ` through a stream in two writes
/// and closes it, reporting the answer to the close.
const STREAM_FIXTURE: &str = r#"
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
while true; do
  read_msg
  case "$MSG" in
    *'"method":"initialize"'*)
      send "{\"jsonrpc\":\"2.0\",\"id\":$(id_of),\"result\":{\"protocolVersion\":1}}" ;;
    *'"method":"command/run"'*)
      run=$(id_of)
      set -- $(printf '%s' "$MSG" | sed -n 's/.*"args":"\([^"]*\)".*/\1/p')
      send "{\"jsonrpc\":\"2.0\",\"id\":7,\"method\":\"editor/stream/open\",\"params\":{\"buffer\":$1,\"at\":{\"line\":0,\"col\":0}}}"
      read_msg
      s=$(printf '%s' "$MSG" | sed -n 's/.*"stream":\([0-9]*\).*/\1/p')
      send "{\"jsonrpc\":\"2.0\",\"id\":8,\"method\":\"editor/stream/write\",\"params\":{\"stream\":$s,\"text\":\"h\"}}"
      read_msg
      send "{\"jsonrpc\":\"2.0\",\"id\":9,\"method\":\"editor/stream/write\",\"params\":{\"stream\":$s,\"text\":\"i \"}}"
      read_msg
      send "{\"jsonrpc\":\"2.0\",\"id\":10,\"method\":\"editor/stream/close\",\"params\":{\"stream\":$s}}"
      read_msg
      reply=$(printf '%s' "$MSG" | tr -d '"')
      send "{\"jsonrpc\":\"2.0\",\"id\":$run,\"error\":{\"code\":-32000,\"message\":\"answer $reply\"}}" ;;
    *'"method":"shutdown"'*)
      send "{\"jsonrpc\":\"2.0\",\"id\":$(id_of),\"result\":null}" ;;
    *'"method":"exit"'*) exit 0 ;;
  esac
done
"#;

/// Installs `EDIT_FIXTURE` as plugin `edit`, requesting `editor-write`
/// and allowed `allow`, then runs `:Edit` on a fresh buffer. Returns the
/// buffer text afterwards and the message the plugin reported.
fn run_edit_plugin(
    fixture: &str,
    allow: Vec<ruvi_core::plugin_api::Capability>,
) -> (String, String) {
    let tmp = tempfile::tempdir().unwrap();
    let paths = XdgPaths {
        config_dir: tmp.path().join("config"),
        data_dir: tmp.path().join("data"),
        state_dir: tmp.path().join("state"),
    };
    let package = paths.plugins_dir().join("edit");
    let source = package.join("source");
    std::fs::create_dir_all(&source).unwrap();
    std::fs::write(
        package.join("installed.toml"),
        "format = 1\nname = \"edit\"\nurl = \"https://example.com/edit\"\nrev = \"0123456789012345678901234567890123456789\"\n",
    )
    .unwrap();
    std::fs::write(source.join("run.sh"), fixture).unwrap();
    std::fs::write(
        source.join("ruvi-plugin.toml"),
        r#"
[plugin]
name = "edit"
version = "0.1.0"
protocol = 1

[run]
command = ["sh", "run.sh"]

[activation]
commands = [{ name = "Edit", desc = "Insert hi" }]

[permissions]
request = ["editor-write"]
"#,
    )
    .unwrap();
    let config = RuviConfig {
        ..RuviConfig::default()
    }
    .with_plugins(vec![PluginSpec {
        name: "edit".to_owned(),
        url: "https://example.com/edit".to_owned(),
        rev: Some("0123456789012345678901234567890123456789".to_owned()),
        allow,
        ..PluginSpec::default()
    }]);
    let (loaded, _) = Externals::load(
        &config,
        &paths,
        None,
        None,
        Arc::new(|| {}),
        Arc::new(|_| {}),
    );
    let mut externals = loaded.expect("the plugin is installed");
    let mut modal = ModalEngine::new();
    assert_eq!(externals.bind(&mut modal), [] as [&str; 0]);

    let mut editor = ruvi_core::editor::EditorState::new();
    let buffer = editor.open_text("world\n", None);
    let version = editor.buffer(buffer).unwrap().version().0;
    let id = command_id("edit", "Edit");
    assert!(externals.run_command(&id, format!("{} {version}", buffer.0)));

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let mut messages: Vec<String> = Vec::new();
    while !messages.iter().any(|m| m.contains("answer")) && std::time::Instant::now() < deadline {
        messages.extend(externals.poll(&mut editor, &modal).messages);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    externals.shutdown();
    let text = editor.buffer(buffer).unwrap().rope().to_string();
    (text, messages.join("\n"))
}

// Why: the whole path (plugin -> host permission check -> `serve` ->
// buffer) must work, and the answer must carry the new version.
#[test]
fn a_plugin_with_editor_write_edits_a_buffer() {
    use ruvi_core::plugin_api::Capability;
    let (text, message) = run_edit_plugin(EDIT_FIXTURE, vec![Capability::EditorWrite]);
    assert_eq!(text, "hi world\n");
    assert!(message.contains("version"), "{message}");
}

// Why: the stream path (open, queued writes answered after the per-frame
// flush, close) must work end to end through the host.
#[test]
fn a_plugin_streams_text_into_a_buffer() {
    use ruvi_core::plugin_api::Capability;
    let (text, message) = run_edit_plugin(STREAM_FIXTURE, vec![Capability::EditorWrite]);
    assert_eq!(text, "hi world\n");
    assert!(message.contains("result"), "{message}");
}

// Why: a plugin the user did not allow `editor-write` must not change
// any text, whatever its manifest requests.
#[test]
fn a_plugin_without_editor_write_cannot_edit() {
    let (text, message) = run_edit_plugin(EDIT_FIXTURE, Vec::new());
    assert_eq!(text, "world\n");
    assert!(message.contains("-32010"), "{message}");
}

// Why: `:PluginRestart <name>` must call `PluginHost::reset`, clear
// `PluginState::Quarantined`, and let subsequent commands run in-session.
#[test]
fn restart_plugin_revives_a_quarantined_plugin_in_session() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = XdgPaths {
        config_dir: tmp.path().join("config"),
        data_dir: tmp.path().join("data"),
        state_dir: tmp.path().join("state"),
    };
    let flag = tmp.path().join("healthy");
    let package = paths.plugins_dir().join("flaky");
    let source = package.join("source");
    std::fs::create_dir_all(&source).unwrap();
    std::fs::write(
        package.join("installed.toml"),
        "format = 1\nname = \"flaky\"\nurl = \"https://example.com/flaky\"\nrev = \"0123456789012345678901234567890123456789\"\n",
    )
    .unwrap();
    let script = format!(
        "if [ ! -f \"{}\" ]; then exit 1; fi\n{FIXTURE}",
        flag.display()
    );
    std::fs::write(source.join("run.sh"), script).unwrap();
    std::fs::write(
        source.join("ruvi-plugin.toml"),
        r#"
[plugin]
name = "flaky"
version = "0.1.0"
protocol = 1

[run]
command = ["sh", "run.sh"]

[activation]
commands = [{ name = "Flaky", desc = "Run flaky" }]
"#,
    )
    .unwrap();

    let mut config = RuviConfig::default().with_plugins(vec![PluginSpec {
        name: "flaky".to_owned(),
        url: "https://example.com/flaky".to_owned(),
        rev: Some("0123456789012345678901234567890123456789".to_owned()),
        ..PluginSpec::default()
    }]);
    config.plugin_host.max_restarts = 1;
    config.plugin_host.backoff_ms = 50;
    config.plugin_host.backoff_max_ms = 50;

    let (loaded, warnings) = Externals::load(
        &config,
        &paths,
        None,
        None,
        Arc::new(|| {}),
        Arc::new(|_| {}),
    );
    assert!(warnings.is_empty(), "{warnings:?}");
    let mut externals = loaded.expect("plugin loaded");
    let mut editor = EditorState::new();
    let modal = ModalEngine::new();
    let cmd_id = CommandId::new("plugin.flaky.Flaky");

    // Crash until quarantined.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    for _ in 0..2 {
        assert!(externals.run_command(&cmd_id, String::new()));
        let mut got = false;
        while !got && std::time::Instant::now() < deadline {
            got = !externals.poll(&mut editor, &modal).messages.is_empty();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert_eq!(
        externals.status()["flaky"].state,
        PluginState::Quarantined,
        "{:?}",
        externals.status()
    );

    // Fix the external issue and run `:PluginRestart flaky`.
    std::fs::write(&flag, "ok").unwrap();
    let msg = externals.restart_plugin(Some("flaky"));
    assert!(msg.contains("flaky"), "{msg}");
    while externals.status()["flaky"].state != PluginState::Running
        && std::time::Instant::now() < deadline
    {
        let _ = externals.poll(&mut editor, &modal);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(externals.status()["flaky"].state, PluginState::Running);

    // Subsequent commands now execute against the revived plugin.
    assert!(externals.run_command(&cmd_id, "after".to_owned()));
    let mut messages: Vec<String> = Vec::new();
    while !messages.iter().any(|m| m.contains("boom after")) && std::time::Instant::now() < deadline
    {
        messages.extend(externals.poll(&mut editor, &modal).messages);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(
        messages.iter().any(|m| m.contains("boom after")),
        "{messages:?}"
    );
    externals.shutdown();
}
