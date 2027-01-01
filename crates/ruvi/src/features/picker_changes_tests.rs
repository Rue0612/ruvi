use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use ruvi_core::editor::EditorState;
use ruvi_modal::{KeyCode, KeyModifiers, KeyPress, KeymapRegistry};
use ruvi_tui::ui::{CellGrid, UiTheme};

use super::*;
use crate::config::PickerLayout;
use crate::features::picker::{Hooks, PLUGIN_NAME, plugin_spec};
use crate::plugin::PluginHost;

const SCREEN: (u16, u16) = (100, 30);

fn git(root: &Path, args: &[&str]) {
    let done = Command::new("git")
        .current_dir(root)
        .args(["-c", "user.name=t", "-c", "user.email=t@t"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .output();
    assert!(done.unwrap().status.success(), "{args:?}");
}

/// The list over `root`, once Git answered.
fn open(root: &Path) -> PluginHost {
    let mut host = PluginHost::new();
    let layout = PickerLayout::default();
    host.register(plugin_spec(root.into(), false, layout, Hooks::default()));
    assert!(host.load(PLUGIN_NAME));
    host.get_mut::<Picker>().unwrap().open_changes();
    let end = Instant::now() + Duration::from_secs(10);
    while !host.get_mut::<Picker>().unwrap().poll() {
        assert!(Instant::now() < end, "Git answers");
        thread::sleep(Duration::from_millis(2));
    }
    host
}

fn press(host: &mut PluginHost, code: KeyCode) -> Vec<HostRequest> {
    let key = KeyPress::new(code, KeyModifiers::NONE);
    host.handle_key(key, &EditorState::new(), &KeymapRegistry::new(), SCREEN)
        .expect("the list has focus")
}

fn screen(host: &PluginHost) -> String {
    let mut grid = CellGrid::new(SCREEN.0, SCREEN.1);
    host.render(&mut grid, &UiTheme::default());
    (0..SCREEN.1).map(|row| grid.row_text(row) + "\n").collect()
}

fn repository() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q"]);
    std::fs::write(dir.path().join("gone.rs"), "a\n").unwrap();
    git(dir.path(), &["add", "-A"]);
    git(dir.path(), &["commit", "-qm", "one"]);
    dir
}

#[test]
fn a_changed_file_opens_and_a_deleted_one_only_says_so() {
    let dir = repository();
    let root = dir.path();
    std::fs::remove_file(root.join("gone.rs")).unwrap();
    std::fs::write(root.join("new.rs"), "a\n").unwrap();

    let mut host = open(root);
    let shown = screen(&host);
    let row = |name: &str| shown.lines().find(|line| line.contains(name)).unwrap();
    assert!(row("gone.rs").trim_end().ends_with('D'), "{shown}");
    assert!(row("new.rs").trim_end().ends_with('?'), "{shown}");
    let said = HostRequest::Message("gone.rs is deleted".to_owned());
    assert_eq!(press(&mut host, KeyCode::Enter), [said]);

    let mut host = open(root);
    press(&mut host, KeyCode::Char('n'));
    press(&mut host, KeyCode::Char('e'));
    let opened = HostRequest::OpenFile(root.join("new.rs"));
    assert_eq!(press(&mut host, KeyCode::Enter), [opened]);
}

#[test]
fn an_empty_list_says_why() {
    let dir = repository();
    assert!(screen(&open(dir.path())).contains(NO_CHANGES));
    let outside = tempfile::tempdir().unwrap();
    assert!(screen(&open(outside.path())).contains(NO_REPOSITORY));
}
