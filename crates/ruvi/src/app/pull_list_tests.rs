use std::path::Path;
use std::time::Duration;

use super::super::late_plugins::PluginLoader;
use super::super::services::externals_tick;
use super::*;
use crate::external_plugins::Externals;
use crate::external_plugins::home_e2e_tests::install_fixture;
use crate::external_plugins::pull_list_actions::WantedPull;
use crate::plugin::PluginHost;
use ruvi_core::plugin_api::Capability;
use ruvi_core::pull_request::PullRequestText;

/// A plugin that asks for the list once it runs, and answers with one pull
/// request whose title is the message it got.
const LISTER: &str = r#"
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
    *'"method":"initialized"'*)
      send '{"jsonrpc":"2.0","id":5,"method":"pull-request/browse"}' ;;
    *'"method":"pull-request/list"'*)
      params=$(printf '%s' "$MSG" | sed -n 's/.*"params":\({[^}]*}\).*/\1/p' | tr -d '"')
      send "{\"jsonrpc\":\"2.0\",\"id\":$(id_of),\"result\":{\"pulls\":[{\"number\":9,\"title\":\"$params\",\"author\":\"a\",\"base\":\"main\",\"commit\":\"0\"}]}}" ;;
    *'"method":"shutdown"'*)
      send "{\"jsonrpc\":\"2.0\",\"id\":$(id_of),\"result\":null}" ;;
    *'"method":"exit"'*) exit 0 ;;
  esac
done
"#;
/// How long to wait for the plugin.
const PATIENCE: Duration = Duration::from_secs(10);
const COLS: u16 = 80;
const ROWS: u16 = 24;

fn git(folder: &Path, args: &[&str]) {
    let mut git = std::process::Command::new("git");
    let done = git.current_dir(folder).args(args).output().unwrap();
    assert!(done.status.success(), "{args:?}: {done:?}");
}

/// A project whose `origin` is `o/r` on GitHub.
fn project(folder: &Path) {
    std::fs::create_dir_all(folder).unwrap();
    git(folder, &["init", "-q", "-b", "main"]);
    let origin = "https://github.com/o/r.git";
    git(folder, &["remote", "add", "origin", origin]);
    let who = ["-c", "user.name=a", "-c", "user.email=a@example.com"];
    let commit = ["-c", "commit.gpgsign=false", "commit", "-q"];
    let empty = ["--allow-empty", "-m", "start"];
    git(folder, &[&who[..], &commit, &empty].concat());
    git(folder, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
}

/// The rows of the screen once `want` is there.
fn screen_with(
    want: &str,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    services: &mut RuntimeServices,
) -> Vec<String> {
    let deadline = Instant::now() + PATIENCE;
    loop {
        let _ = externals_tick(editor, modal, services);
        let mut grid = CellGrid::new(COLS, ROWS);
        let ui = services.externals.as_ref().unwrap().plugin_ui();
        super::super::plugin_ui::draw_tab(ui, editor, &mut grid, &UiTheme::default());
        let rows: Vec<_> = (0..ROWS).map(|row| grid.row_raw_text(row)).collect();
        if rows.iter().any(|row| row.contains(want)) {
            return rows;
        }
        assert!(Instant::now() < deadline, "no `{want}` in {rows:#?}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// From the plugin's question to the screen: it learns the repository and
/// nothing else.
#[test]
fn a_plugin_brings_the_list_to_the_screen() {
    let tmp = tempfile::tempdir().unwrap();
    let folder = tmp.path().join("project");
    project(&folder);
    let paths = XdgPaths::from_dirs(
        tmp.path().join("config"),
        tmp.path().join("data"),
        tmp.path().join("state"),
    );
    let config = install_fixture(&paths, "lister", LISTER, Capability::PullRequests);
    let (events, _kept) = std::sync::mpsc::sync_channel(100);
    let mut services = RuntimeServices::bare(PluginHost::new());
    services.late_plugins = PluginLoader::new(folder, &events);
    services.event_tx = events;
    let (loaded, warnings) = Externals::load(
        &config,
        &paths,
        None,
        None,
        Arc::new(|| {}),
        Arc::new(|_| {}),
    );
    assert!(warnings.is_empty(), "{warnings:?}");
    let mut externals = loaded.unwrap();
    let id = external_plugins::command_id("lister", "Any");
    assert!(externals.run_command(&id, String::new()));
    services.externals = Some(externals);

    let mut editor = EditorState::new();
    editor.open_text("mine\n", None);
    editor.set_viewport(COLS, ROWS);
    let mut modal = ModalEngine::new();
    let rows = screen_with("#9", &mut editor, &mut modal, &mut services);
    assert!(rows.iter().any(|row| row.contains("Plugin lister: o/r")));
    let told = rows.iter().find(|row| row.contains("#9")).unwrap();
    assert!(told.contains("{repository:o/r}"), "{told}");
    services.externals.as_mut().unwrap().shutdown();
}

/// The list is of one repository, and its numbers mean nothing in another.
#[test]
fn the_code_comes_only_from_the_repository_of_the_list() {
    let tmp = tempfile::tempdir().unwrap();
    project(tmp.path());
    let found = project_in(tmp.path()).unwrap();
    assert_eq!((&*found.repository, &*found.base), ("o/r", "main"));
    let wanted = WantedPull {
        number: 1,
        repository: "o/other".to_owned(),
        base: "main".to_owned(),
        text: PullRequestText::new("T", ""),
    };
    let to = Destination::find(tmp.path()).unwrap();
    let why = super::super::pull_read::code_of(wanted, &to).unwrap_err();
    assert_eq!(why, "the list is of o/other, and this project is o/r now");

    let elsewhere = ["remote", "set-url", "--push", "origin"];
    let fork = "https://github.com/me/r.git";
    git(tmp.path(), &[&elsewhere[..], &[fork]].concat());
    let why = project_in(tmp.path()).unwrap_err();
    assert!(why.contains("gets its code from o/r"), "{why}");
}
