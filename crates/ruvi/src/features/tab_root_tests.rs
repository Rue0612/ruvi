//! Regression: after a plugin opens a tab on another root (`tab/open`, for
//! example an agent's git worktree), the file tree and the picker must show
//! that root while the tab is active, and the project again on an ordinary
//! tab. They used to keep the project root they were created with.

use std::fs;
use std::path::Path;

use ruvi_core::editor::{EditorState, FloatId};
use ruvi_modal::{CommandId, KeymapRegistry};

use super::file_tree::{self, FileTree};
use super::picker::{self, FILES_COMMAND, Picker};
use crate::plugin::PluginHost;

const TERM: (u16, u16) = (100, 30);

fn run(host: &mut PluginHost, command: &str) {
    let (editor, registry) = (EditorState::new(), KeymapRegistry::new());
    host.dispatch_command(&CommandId::new(command), &editor, &registry, TERM)
        .expect("a built-in feature owns the command");
}

fn tree_root(host: &PluginHost) -> &Path {
    host.get::<FileTree>().unwrap().root()
}

fn picker_files(host: &PluginHost) -> Vec<&str> {
    host.get::<Picker>().unwrap().visible_files()
}

#[test]
fn file_tree_and_picker_follow_the_active_tab_root() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project");
    let worktree = dir.path().join("plugin-data/worktrees/agent");
    for (root, file) in [(&project, "main.rs"), (&worktree, "agent.rs")] {
        fs::create_dir_all(root).unwrap();
        fs::write(root.join(file), "").unwrap();
    }
    let mut host = PluginHost::new();
    host.register(file_tree::plugin_spec(
        project.clone(),
        FloatId(1),
        false,
        std::sync::Arc::new(|| {}),
        std::sync::Arc::new(|_: &std::path::Path, _| Vec::new()),
        Box::new(crate::features::file_preview::FilePreview::new(
            std::sync::Arc::new(|| {}),
        )),
    ));
    host.register(picker::plugin_spec(
        project.clone(),
        false,
        crate::config::PickerLayout::default(),
        picker::Hooks::default(),
    ));

    // The plugin tab is active: both features show the worktree.
    host.set_tab_root(Some(&worktree));
    run(&mut host, "file_tree.toggle");
    assert_eq!(tree_root(&host), worktree);
    run(&mut host, FILES_COMMAND);
    host.get_mut::<Picker>().unwrap().wait_for_idle();
    assert_eq!(picker_files(&host), ["agent.rs"]);
    run(&mut host, "file_tree.toggle");

    // Back on an ordinary tab: both show the project again.
    host.set_tab_root(None);
    run(&mut host, "file_tree.toggle");
    assert_eq!(tree_root(&host), project);
    run(&mut host, FILES_COMMAND);
    host.get_mut::<Picker>().unwrap().wait_for_idle();
    assert_eq!(picker_files(&host), ["main.rs"]);
}
