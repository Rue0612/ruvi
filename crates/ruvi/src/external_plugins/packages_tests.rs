//! End-to-end test of the package bridge (`packages/list`, `packages/run`)
//! with a real process: a plugin written in `sh` sends the call named by its
//! command arguments and reports the answer it got as a command error, which
//! the test reads on the command line. Nothing here uses the network.

use std::sync::Arc;
use std::time::{Duration, Instant};

use ruvi_core::overlays::DialogInput;
use ruvi_core::packages::plugins::PluginSpec;
use ruvi_core::plugin_api::Capability;

use super::*;
use crate::app::dialog::{DialogAction, DialogResolution, DialogState, draw_for_test};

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
call() { send "{\"jsonrpc\":\"2.0\",\"id\":7,\"method\":\"$1\",\"params\":$2}"; }
while true; do
  read_msg
  case "$MSG" in
    *'"method":"initialize"'*)
      send "{\"jsonrpc\":\"2.0\",\"id\":$(id_of),\"result\":{\"protocolVersion\":1}}" ;;
    *'"method":"command/run"'*)
      run=$(id_of)
      what=$(printf '%s' "$MSG" | sed -n 's/.*"args":"\([^"]*\)".*/\1/p')
      case "$what" in
        list) call packages/list null ;;
        remove) call packages/run '{"op":"remove","kind":"server","names":["taplo"]}' ;;
        unknown) call packages/run '{"op":"install","kind":"grammar","names":["nonexistent-zzz"]}' ;;
        bad) call packages/run '{"op":"install","kind":"grammar","names":["../x"]}' ;;
      esac
      read_msg
      reply=$(printf '%s' "$MSG" | tr -d '"')
      send "{\"jsonrpc\":\"2.0\",\"id\":$run,\"error\":{\"code\":-32000,\"message\":\"answer $reply\"}}" ;;
    *'"method":"shutdown"'*)
      send "{\"jsonrpc\":\"2.0\",\"id\":$(id_of),\"result\":null}" ;;
    *'"method":"exit"'*) exit 0 ;;
  esac
done
"#;

/// The two package capabilities, as a manifest asks for them.
const BOTH: &str = r#""packages-read", "packages-write""#;
const BOTH_ALLOWED: [Capability; 2] = [Capability::PackagesRead, Capability::PackagesWrite];

struct Rig {
    _tmp: tempfile::TempDir,
    externals: Externals,
    editor: ruvi_core::editor::EditorState,
    modal: ModalEngine,
}

/// A plugin that requests `request` and is allowed `allow`.
fn rig(request: &str, allow: Vec<Capability>) -> Rig {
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
    let manifest = format!(
        r#"
[plugin]
name = "demo"
version = "0.1.0"
protocol = 1

[run]
command = ["sh", "run.sh"]

[activation]
commands = [{{ name = "Pkg", desc = "Call the package bridge" }}]

[permissions]
request = [{request}]
"#
    );
    std::fs::write(source.join("ruvi-plugin.toml"), manifest).unwrap();
    let config = RuviConfig {
        ..RuviConfig::default()
    }
    .with_plugins(vec![PluginSpec {
        name: "demo".to_owned(),
        url: "https://example.com/demo".to_owned(),
        rev: Some("0123456789012345678901234567890123456789".to_owned()),
        allow,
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
    Rig {
        _tmp: tmp,
        externals: loaded.expect("installed"),
        editor: ruvi_core::editor::EditorState::new(),
        modal: ModalEngine::new(),
    }
}

impl Rig {
    /// Runs `:Pkg <what>`. When the plugin's call makes Ruvi open a modal
    /// dialog, feeds `answer` through `DialogState`. Returns the opened dialog
    /// (if any) and what the plugin reported.
    fn run(
        &mut self,
        what: &str,
        answer: Option<DialogInput>,
    ) -> (Option<ruvi_core::overlays::DialogSnapshot>, String) {
        assert!(
            self.externals
                .run_command(&command_id("demo", "Pkg"), what.to_owned())
        );
        let mut dialog_state = DialogState::default();
        let (mut opened, mut messages) = (None, Vec::new());
        let deadline = Instant::now() + Duration::from_secs(20);
        while messages.is_empty() && Instant::now() < deadline {
            messages.extend(
                self.externals
                    .poll(&mut self.editor, &self.modal)
                    .messages
                    .into_iter()
                    .map(|m| m.text),
            );
            if let Some(dialog) = self.externals.take_package_dialog() {
                opened = Some(dialog.clone());
                assert!(dialog_state.open_package_confirm(&mut self.editor, dialog));
                draw_for_test(&mut self.editor);
                let input = answer.expect("the test did not expect a dialog");
                let Some(DialogAction::Resolved { resolution, .. }) =
                    dialog_state.feed_input(input, &mut self.editor)
                else {
                    panic!("expected dialog to resolve");
                };
                let allow = resolution == DialogResolution::Chosen(packages::ALLOW_CHOICE);
                let note = self.externals.answer_package_dialog(allow);
                assert!(note.is_some(), "the dialog answered the request");
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        (opened, messages.join("\n"))
    }
}

#[test]
fn list_answers_with_the_known_packages() {
    let mut rig = rig(BOTH, BOTH_ALLOWED.to_vec());
    let (question, answer) = rig.run("list", None);
    assert_eq!(question, None);
    assert!(answer.contains("packages:["), "{answer}");
    assert!(answer.contains("rust_analyzer"), "{answer}");
    rig.externals.shutdown();
}

#[test]
fn a_plugin_without_the_permission_is_refused() {
    let mut rig = rig("", vec![]);
    let (_, answer) = rig.run("list", None);
    assert!(answer.contains("-32010"), "{answer}");
    rig.externals.shutdown();
}

#[test]
fn bad_package_names_are_refused_before_anything_runs() {
    let mut rig = rig(BOTH, BOTH_ALLOWED.to_vec());
    let (question, answer) = rig.run("bad", None);
    assert_eq!(question, None);
    assert!(answer.contains("not a package name"), "{answer}");
    rig.externals.shutdown();
}

#[test]
fn a_change_that_is_not_a_removal_runs_without_asking() {
    let mut rig = rig(BOTH, BOTH_ALLOWED.to_vec());
    let (question, answer) = rig.run("unknown", None);
    assert_eq!(question, None, "installing a grammar needs no question");
    assert!(answer.contains("nonexistent-zzz"), "{answer}");
    rig.externals.shutdown();
}

#[test]
fn removing_waits_for_the_user_and_enter_or_deny_declines_it() {
    let mut rig = rig(BOTH, BOTH_ALLOWED.to_vec());
    let (dialog, answer) = rig.run("remove", Some(DialogInput::Confirm));
    let dialog = dialog.expect("expected package confirmation dialog");
    assert_eq!(dialog.asker.as_deref(), Some("Plugin demo"));
    assert_eq!(dialog.title, "Allow package change?");
    assert_eq!(dialog.body[0], "Plugin demo wants to remove server:");
    assert_eq!(dialog.body[1], "taplo");
    assert_eq!(dialog.selected, packages::DENY_CHOICE);
    assert!(answer.contains("-32010"), "{answer}");
    assert!(answer.contains("declined"), "{answer}");
    rig.externals.shutdown();
}

#[test]
fn allowing_runs_the_removal_through_the_package_manager() {
    let mut rig = rig(BOTH, BOTH_ALLOWED.to_vec());
    let (dialog, answer) = rig.run("remove", Some(DialogInput::Pick(1)));
    assert!(dialog.is_some());
    // `taplo` is not installed here, so the manager reports a failure for it:
    // the plugin gets the manager's answer, not a denial.
    assert!(!answer.contains("-32010"), "{answer}");
    assert!(answer.contains("taplo"), "{answer}");
    assert!(answer.contains("ok:false"), "{answer}");
    rig.externals.shutdown();
}
