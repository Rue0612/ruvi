//! End-to-end test of the home screen with a real process: a tiny plugin
//! written in `sh` answers `home/show` with a `home` view, and hears
//! `ui/closed` when the user starts working (decision 0019).

use std::sync::Arc;
use std::time::{Duration, Instant};

use ruvi_core::packages::plugins::PluginSpec;
use ruvi_core::plugin_api::Capability;

use super::views::{PluginViews, ViewSizes};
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
    *'"method":"home/show"'*)
      cols=$(printf '%s' "$MSG" | sed -n 's/.*"cols":\([0-9]*\).*/\1/p')
      rows=$(printf '%s' "$MSG" | sed -n 's/.*"rows":\([0-9]*\).*/\1/p')
      send '{"jsonrpc":"2.0","id":20,"method":"ui/open","params":{"kind":"home","lines":[[{"text":"▀","style":"brand","bg":"brand-dark"}],[{"text":"ruvi"}]]}}'
      if [ -n "$cols" ]; then notify "shown ${cols}x${rows}" 21; else notify shown 21; fi ;;
    *'"method":"ui/closed"'*) notify closed 22 ;;
    *'"method":"shutdown"'*)
      send "{\"jsonrpc\":\"2.0\",\"id\":$(id_of),\"result\":null}" ;;
    *'"method":"exit"'*) exit 0 ;;
  esac
done
"#;

/// How long to wait for the plugin's answer.
const PATIENCE: Duration = Duration::from_secs(10);
/// How long to wait to see that nothing happens.
const QUIET: Duration = Duration::from_millis(300);
const REV: &str = "0123456789012345678901234567890123456789";

struct Rig {
    _tmp: tempfile::TempDir,
    externals: Externals,
    modal: ModalEngine,
    views: PluginViews,
    editor: EditorState,
}

fn rig() -> Rig {
    let tmp = tempfile::tempdir().unwrap();
    let paths = XdgPaths {
        config_dir: tmp.path().join("config"),
        data_dir: tmp.path().join("data"),
        state_dir: tmp.path().join("state"),
    };
    let config = install_home_fixture(&paths);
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
        modal: ModalEngine::new(),
        views: test_views(),
        editor: EditorState::new(),
    }
}

/// View sizes for tests that serve `ui/*` calls.
pub(crate) fn test_views() -> PluginViews {
    PluginViews::new(ViewSizes {
        float_width: 60,
        float_height: 70,
        panel_width: 40,
        panel_height: 40,
    })
}

/// Installs the `home` test plugin under `paths`, as a sync would, and
/// returns a config that lists it and names it as the home.
pub(crate) fn install_home_fixture(paths: &XdgPaths) -> RuviConfig {
    RuviConfig {
        home: "home".to_owned(),
        ..install_fixture(paths, "home", FIXTURE, Capability::Ui)
    }
}

/// Installs the `sh` program `script` as plugin `name`, and returns a config
/// that lists it with the permission `needs`.
pub(crate) fn install_fixture(
    paths: &XdgPaths,
    name: &str,
    script: &str,
    needs: Capability,
) -> RuviConfig {
    let package = paths.plugins_dir().join(name);
    let source = package.join("source");
    let url = format!("https://example.com/{name}");
    std::fs::create_dir_all(&source).unwrap();
    std::fs::write(
        package.join("installed.toml"),
        format!("format = 1\nname = \"{name}\"\nurl = \"{url}\"\nrev = \"{REV}\"\n"),
    )
    .unwrap();
    std::fs::write(source.join("run.sh"), script).unwrap();
    std::fs::write(
        source.join("ruvi-plugin.toml"),
        format!(
            "[plugin]\nname = \"{name}\"\nversion = \"0.1.0\"\nprotocol = 1\n\n[run]\ncommand = [\"sh\", \"run.sh\"]\n\n[permissions]\nrequest = [\"{needs}\"]\n"
        ),
    )
    .unwrap();
    RuviConfig::default().with_plugins(vec![PluginSpec {
        name: name.to_owned(),
        url,
        rev: Some(REV.to_owned()),
        allow: vec![needs],
        ..PluginSpec::default()
    }])
}

impl Rig {
    /// Polls and serves until `messages` has `count` entries or `wait` ends.
    fn serve(&mut self, count: usize, wait: Duration) -> Vec<String> {
        let deadline = Instant::now() + wait;
        let mut messages = Vec::new();
        while messages.len() < count && Instant::now() < deadline {
            let update = self.externals.poll(&mut self.editor, &self.modal);
            messages.extend(update.messages);
            messages.extend(self.externals.serve_ui(
                update.ui_calls,
                &mut self.views,
                &mut self.modal,
            ));
            self.externals.flush_plugin_ui(&mut self.editor);
            std::thread::sleep(Duration::from_millis(10));
        }
        messages
    }
}

#[test]
fn the_home_plugin_draws_the_home_and_hears_when_it_goes_away() {
    let mut rig = rig();
    rig.externals
        .start_startup_plugins(Some("home"), Some((80, 24)));
    assert_eq!(rig.serve(1, PATIENCE), ["home: shown 80x22"]);
    assert_eq!(rig.externals.plugin_ui().home.owner(), Some("home"));
    assert!(!rig.views.has_open(), "the home is not a window");

    // Resizing while the home is open notifies the plugin with the new editor area.
    rig.externals.resize_home(80, 24);
    rig.externals.resize_home(100, 30);
    assert_eq!(rig.serve(1, PATIENCE), ["home: shown 100x28"]);

    assert!(!rig.externals.dismiss_home(false), "nothing started yet");
    assert!(rig.externals.dismiss_home(true));
    assert_eq!(rig.externals.plugin_ui().home.owner(), None);
    assert_eq!(rig.serve(1, PATIENCE), ["home: closed"]);

    // Resizing after dismissal does not re-notify the closed home plugin.
    rig.externals.resize_home(120, 40);
    assert_eq!(rig.serve(1, QUIET), [] as [&str; 0]);
    rig.externals.shutdown();
}

#[test]
fn without_home_the_plugin_is_not_started() {
    let mut rig = rig();
    rig.externals.start_startup_plugins(None, Some((80, 24)));
    assert_eq!(rig.serve(1, QUIET), [] as [&str; 0]);
    assert_eq!(rig.externals.plugin_ui().home.owner(), None);
    rig.externals
        .start_startup_plugins(Some("missing"), Some((80, 24)));
    assert!(!rig.externals.plugin_ui().home.is_pending());
    rig.externals.shutdown();
}
