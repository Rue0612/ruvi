//! End-to-end test of plugin windows, keys and commands with a real process:
//! a tiny "store" plugin written in `sh` opens a list view, registers a
//! command, and reacts to the key the user presses in the view.

use std::sync::Arc;
use std::time::{Duration, Instant};

use ruvi_core::packages::plugins::PluginSpec;
use ruvi_core::plugin_api::Capability;
use ruvi_modal::{Action, DispatchOutcome, KeyPress};
use ruvi_protocols::plugin::{CommandArg, CommandRegisterParams, Span, View, ViewKey};

use super::views::{Outgoing, PluginViews, ViewSizes};
use super::*;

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
notify() { send "{\"jsonrpc\":\"2.0\",\"id\":$2,\"method\":\"ui/notify\",\"params\":{\"message\":\"$1\"}}"; }
while true; do
  read_msg
  case "$MSG" in
    *'"method":"initialize"'*)
      send "{\"jsonrpc\":\"2.0\",\"id\":$(id_of),\"result\":{\"protocolVersion\":1}}" ;;
    *'"method":"command/run"'*)
      send '{"jsonrpc":"2.0","id":20,"method":"ui/open","params":{"kind":"float","title":"Store","list":true,"lines":[[{"text":"rust","style":"accent"}],[{"text":"taplo","style":"muted"}]],"keys":[{"key":"i","action":"install","desc":"install"}]}}'
      send '{"jsonrpc":"2.0","id":21,"method":"command/register","params":{"name":"StoreRefresh","desc":"Refresh"}}'
      notify opened 22
      send "{\"jsonrpc\":\"2.0\",\"id\":$(id_of),\"result\":null}" ;;
    *'"method":"ui/key"'*)
      action=$(printf '%s' "$MSG" | sed -n 's/.*"action":"\([^"]*\)".*/\1/p')
      line=$(printf '%s' "$MSG" | sed -n 's/.*"line":\([0-9]*\).*/\1/p')
      notify "key $action $line" 23 ;;
    *'"method":"ui/closed"'*) notify closed 24 ;;
    *'"method":"shutdown"'*)
      send "{\"jsonrpc\":\"2.0\",\"id\":$(id_of),\"result\":null}" ;;
    *'"method":"exit"'*) exit 0 ;;
  esac
done
"#;

const SIZES: ViewSizes = ViewSizes {
    float_width: 60,
    float_height: 70,
    panel_width: 40,
    panel_height: 40,
};

struct Rig {
    _tmp: tempfile::TempDir,
    externals: Externals,
    modal: ModalEngine,
    views: PluginViews,
}

fn rig(allow: Vec<Capability>) -> Rig {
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
commands = [{ name = "Store", desc = "Open the store" }]
keys = [{ mode = "n", lhs = "<leader>js", command = "Store", desc = "Store" }]

[permissions]
request = ["ui"]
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
    let mut modal = ModalEngine::new();
    let externals = loaded.expect("installed");
    assert_eq!(externals.bind(&mut modal), [] as [&str; 0]);
    Rig {
        _tmp: tmp,
        externals,
        modal,
        views: PluginViews::new(SIZES),
    }
}

impl Rig {
    /// Polls and serves until `messages` has `count` entries.
    fn serve_until(&mut self, count: usize) -> Vec<String> {
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut messages = Vec::new();
        // These tests exercise views only; the editor is a blank one.
        let mut editor = ruvi_core::editor::EditorState::new();
        while messages.len() < count && Instant::now() < deadline {
            let update = self.externals.poll(&mut editor, &self.modal);
            messages.extend(update.messages.into_iter().map(|m| m.text));
            messages.extend(
                self.externals
                    .serve_ui(update.ui_calls, &mut self.views, &mut self.modal)
                    .into_iter()
                    .map(|m| m.text),
            );
            self.externals.flush_views(&mut self.views);
            std::thread::sleep(Duration::from_millis(10));
        }
        messages
    }

    fn run_store(&mut self) {
        assert!(
            self.externals
                .run_command(&command_id("demo", "Store"), String::new())
        );
    }
}

#[test]
fn a_plugin_opens_a_view_registers_a_command_and_gets_the_keys() {
    let mut rig = rig(vec![Capability::Ui]);
    rig.run_store();
    let messages = rig.serve_until(1);
    assert_eq!(messages, ["demo: opened"]);
    assert!(rig.views.has_open(), "ui/open opened a view");

    // The command the plugin registered at run time is an Ex command now.
    let mut editor = ruvi_core::editor::EditorState::new();
    let ctx = ruvi_modal::ScopeContext::new(editor.active_buffer_id());
    for ch in ":StoreRefresh".chars() {
        for action in rig.modal.handle_key(KeyPress::char(ch), &ctx) {
            let _ = rig.modal.execute_action(action, &mut editor);
        }
    }
    let out = rig
        .modal
        .execute_action(Action::SubmitCommand, &mut editor)
        .unwrap();
    let DispatchOutcome::Custom(id) = out else {
        panic!("expected a plugin command, got {out:?}");
    };
    assert_eq!(id.as_str(), "plugin.demo.StoreRefresh");

    // `j` then `i` in the view: the plugin hears `install` on line 1.
    let term = (100, 30);
    rig.views.handle_key_inner(KeyPress::char('j'), term);
    rig.views.handle_key_inner(KeyPress::char('i'), term);
    rig.externals.flush_views(&mut rig.views);
    assert_eq!(rig.serve_until(1), ["demo: key install 1"]);

    // `q` closes the view and the plugin is told.
    rig.views.handle_key_inner(KeyPress::char('q'), term);
    rig.externals.flush_views(&mut rig.views);
    assert_eq!(rig.serve_until(1), ["demo: closed"]);
    assert!(!rig.views.has_open());
    rig.externals.shutdown();
}

#[test]
fn views_of_a_plugin_that_is_not_running_are_closed() {
    let mut rig = rig(vec![Capability::Ui]);
    // The plugin never started, so a stray view of it cannot stay.
    rig.views
        .open("demo", ruvi_protocols::plugin::View::default())
        .unwrap();
    assert!(rig.externals.flush_views(&mut rig.views));
    assert!(!rig.views.has_open());
}

#[test]
fn without_the_ui_capability_the_calls_fail_before_reaching_the_views() {
    let mut rig = rig(Vec::new());
    rig.run_store();
    // The host refuses `ui/open` (no `ui` grant): no view appears.
    let _ = rig.serve_until(1);
    assert!(!rig.views.has_open());
    rig.externals.shutdown();
}

#[test]
fn commands_are_validated_and_never_shadow_built_ins() {
    let mut rig = rig(vec![Capability::Ui]);
    let mut register = |name: &str| {
        let params = CommandRegisterParams {
            name: name.to_owned(),
            desc: String::new(),
            args: Vec::new(),
            complete: false,
        };
        rig.externals
            .register_command("demo", &params, &mut rig.modal)
    };
    assert!(register("Fresh").is_ok());
    assert!(register("Fresh").is_ok(), "registering twice is harmless");
    assert!(
        register("Store").is_ok(),
        "a manifest command is already there"
    );
    for bad in ["lower", "", "With Space", "1Start"] {
        let err = register(bad).unwrap_err();
        assert_eq!(err.code, error_codes::INVALID_PARAMS, "{bad}");
    }
    let err = register("Packages").unwrap_err();
    assert_eq!(err.code, error_codes::REQUEST_FAILED);
    assert!(rig.externals.knows_command("plugin.demo.Store"));
    assert!(!rig.externals.knows_command("plugin.demo.Fresh"));
    assert!(!rig.externals.knows_command("plugin.ghost.Store"));
}

/// What `command/register` says about completion reaches the `:` popup.
#[test]
fn registered_commands_keep_their_description() {
    let mut rig = rig(vec![Capability::Ui]);
    let params = CommandRegisterParams {
        name: "Fresh".to_owned(),
        desc: "Fresh things".to_owned(),
        args: vec![CommandArg {
            name: "now".to_owned(),
            desc: "Right now".to_owned(),
        }],
        complete: true,
    };
    let registered = rig
        .externals
        .register_command("demo", &params, &mut rig.modal);
    assert!(registered.is_ok());
    let command = &rig.modal.user_commands()["Fresh"];
    assert_eq!(command.desc, "Fresh things");
    assert_eq!(command.id.as_str(), "plugin.demo.Fresh");
    assert_eq!(command.args[0].text, "now");
    assert_eq!(command.args[0].detail, "Right now");
    assert!(command.complete);
}

/// A window whose first lines are text starts on its first choice.
#[test]
fn a_view_names_the_line_of_its_cursor() {
    let view = |cursor| View {
        lines: vec![vec![Span::default()]; 5],
        list: true,
        cursor,
        keys: vec![ViewKey {
            key: "i".to_owned(),
            action: "install".to_owned(),
            desc: String::new(),
        }],
        ..View::default()
    };
    let mut views = PluginViews::new(SIZES);
    let id = views.open("store", view(Some(3))).unwrap();
    let line = |views: &mut PluginViews| {
        views.handle_key_inner(KeyPress::char('i'), (80, 24));
        match views.take_outgoing().pop() {
            Some(Outgoing::Key { params, .. }) => params.line,
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(line(&mut views), Some(3));
    views.update("store", id, view(None)).unwrap();
    assert_eq!(line(&mut views), Some(3), "an update keeps it");
    views.update("store", id, view(Some(9))).unwrap();
    assert_eq!(line(&mut views), Some(4), "never past the end");
}

#[test]
fn a_view_is_told_its_room_once_each_time_it_changes() {
    let mut views = PluginViews::new(SIZES);
    views.set_screen(Some((100, 30)));
    let list = ruvi_protocols::plugin::View {
        list: true,
        ..Default::default()
    };
    let id = views.open("demo", list).unwrap();
    let (cols, _) = views.tell_room(id).expect("the screen is known");
    // What it was told at `ui/open` is not said again.
    views.set_screen(Some((100, 30)));
    assert_eq!(views.take_outgoing().len(), 0);

    views.set_screen(Some((60, 30)));
    views.set_screen(Some((60, 30)));
    let sent = views.take_outgoing();
    let [Outgoing::Resized { params, .. }] = sent.as_slice() else {
        panic!("one `ui/resized`, got {}", sent.len());
    };
    assert_eq!(params.view, id);
    assert!(params.cols < cols, "{} < {cols}", params.cols);

    // Too small to draw: nothing to lay out for.
    views.set_screen(Some((10, 3)));
    assert_eq!(views.take_outgoing().len(), 0);
}
