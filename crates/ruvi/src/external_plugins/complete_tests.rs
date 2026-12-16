//! End-to-end test of `:` completion of plugin command arguments with a real
//! process (`:help plugin-completion`): a tiny `sh` plugin declares
//! subcommands in its manifest and answers `command/complete` with ids only
//! it knows, the way `ruvi-harness` completes `:Harness open claude-1`.

use std::sync::Arc;
use std::time::{Duration, Instant};

use ruvi_core::editor::EditorState;
use ruvi_core::packages::plugins::PluginSpec;
use ruvi_modal::{
    CmdlineCompletionSettings, CompletionItem, CompletionQuery, KeyCode, KeyModifiers, KeyPress,
    ScopeContext,
};

use super::*;
use crate::cmdline_completion::ExCompleter;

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
      send "{\"jsonrpc\":\"2.0\",\"id\":$(id_of),\"result\":null}" ;;
    *'"method":"command/complete"'*)
      send "{\"jsonrpc\":\"2.0\",\"id\":$(id_of),\"result\":{\"items\":[{\"name\":\"claude-1\",\"desc\":\"running\"},{\"name\":\"codex-2\"}]}}" ;;
    *'"method":"shutdown"'*)
      send "{\"jsonrpc\":\"2.0\",\"id\":$(id_of),\"result\":null}" ;;
    *'"method":"exit"'*) exit 0 ;;
  esac
done
"#;

const MANIFEST: &str = r#"
[plugin]
name = "demo"
version = "0.1.0"
protocol = 1

[run]
command = ["sh", "run.sh"]

[activation]
commands = [{ name = "Harness", desc = "Agents", complete = true, args = [
  { name = "new", desc = "Create an agent" },
  { name = "open", desc = "Open an agent" },
] }]
"#;

struct Rig {
    _tmp: tempfile::TempDir,
    externals: Externals,
    modal: ModalEngine,
    editor: EditorState,
}

fn rig() -> Rig {
    let tmp = tempfile::tempdir().unwrap();
    let paths = XdgPaths {
        config_dir: tmp.path().join("config"),
        data_dir: tmp.path().join("data"),
        state_dir: tmp.path().join("state"),
    };
    let rev = "0123456789012345678901234567890123456789";
    let package = paths.plugins_dir().join("demo");
    let source = package.join("source");
    std::fs::create_dir_all(&source).unwrap();
    std::fs::write(
        package.join("installed.toml"),
        format!(
            "format = 1\nname = \"demo\"\nurl = \"https://example.com/demo\"\nrev = \"{rev}\"\n"
        ),
    )
    .unwrap();
    std::fs::write(source.join("run.sh"), FIXTURE).unwrap();
    std::fs::write(source.join("ruvi-plugin.toml"), MANIFEST).unwrap();
    let config = RuviConfig::default().with_plugins(vec![PluginSpec {
        name: "demo".to_owned(),
        url: "https://example.com/demo".to_owned(),
        rev: Some(rev.to_owned()),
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
    let externals = loaded.expect("installed");
    let mut modal = ModalEngine::new();
    assert_eq!(externals.bind(&mut modal), [] as [&str; 0]);
    modal.set_cmdline_completion(
        Some(Arc::new(ExCompleter::new())),
        CmdlineCompletionSettings::default(),
    );
    Rig {
        _tmp: tmp,
        externals,
        modal,
        editor: EditorState::new(),
    }
}

impl Rig {
    fn press(&mut self, key: KeyPress) {
        let ctx = ScopeContext::new(self.editor.active_buffer_id());
        for action in self.modal.handle_key(key, &ctx) {
            let _ = self.modal.execute_action(action, &mut self.editor);
        }
    }

    fn type_keys(&mut self, keys: &str) {
        for ch in keys.chars() {
            self.press(KeyPress::char(ch));
        }
    }

    /// The popup's labels, as the user sees them.
    fn popup(&self) -> Vec<String> {
        self.modal
            .cmdline_snapshot()
            .and_then(|s| s.completion)
            .map(|c| c.items.into_iter().map(|(label, _)| label).collect())
            .unwrap_or_default()
    }

    /// What the event loop does: send the completer's question, then wait
    /// for the answer and hand it back.
    fn ask_and_answer(&mut self) -> (CompletionQuery, Vec<CompletionItem>) {
        let query = self.modal.take_completion_query().expect("a question");
        if let Some(answer) = self.externals.request_completion(&query) {
            return answer;
        }
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            let update = self.externals.poll(&mut self.editor, &self.modal);
            if let Some(answer) = update.completions.into_iter().next() {
                return answer;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("no command/complete answer");
    }

    fn wait_running(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            let _ = self.externals.poll(&mut self.editor, &self.modal);
            if self.externals.running().contains("demo") {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("the plugin did not start");
    }
}

#[test]
fn plugin_command_arguments_complete_from_the_manifest_and_the_plugin() {
    let mut rig = rig();
    // Before the plugin runs: the manifest's values, at once, and an empty
    // answer for the question (completion never starts a plugin).
    rig.type_keys(":Harness ");
    assert_eq!(rig.popup(), ["new", "open"]);
    let (query, items) = rig.ask_and_answer();
    assert_eq!(items, []);
    assert!(rig.modal.answer_completion(&query, items, &rig.editor));
    assert!(!rig.externals.running().contains("demo"));

    // Once it runs, the plugin's own values join in for later arguments.
    assert!(
        rig.externals
            .run_command(&command_id("demo", "Harness"), String::new())
    );
    rig.wait_running();
    rig.press(KeyPress::new(KeyCode::Esc, KeyModifiers::NONE));
    rig.type_keys(":Harness open c");
    assert_eq!(rig.popup(), [] as [&str; 0]);
    let (query, items) = rig.ask_and_answer();
    assert_eq!(query.args, "open ", "asked once, as the argument began");
    assert!(rig.modal.answer_completion(&query, items, &rig.editor));
    let mut shown = rig.popup();
    shown.sort();
    assert_eq!(shown, ["claude-1", "codex-2"]);
    rig.type_keys("l");
    assert_eq!(rig.popup(), ["claude-1"]);
    rig.externals.shutdown();
}
