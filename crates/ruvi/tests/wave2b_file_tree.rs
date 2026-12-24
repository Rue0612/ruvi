#![forbid(unsafe_code)]
//! Integration tests for `T2.6` floating rounded File Tree explorer (`crates/ruvi/src/features/file_tree.rs`).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

#[expect(dead_code, reason = "test includes binary module via #[path]")]
#[path = "../src/features/file_tree.rs"]
mod file_tree;
#[expect(dead_code, reason = "test includes binary module via #[path]")]
#[path = "../src/plugin.rs"]
mod plugin;

use compact_str::CompactString;
use file_tree::{
    FileBadge, FileBadgeKind, FileBadgeProvider, FileRenameHook, FileTree, FileTreeOutcome,
    TrashBackend,
};
use ruvi_core::editor::{EditorState, FloatId};
use ruvi_modal::{Action, CommandId, KeyCode, KeyModifiers, KeyPress, KeyScope, ModalEngine, Mode};
use ruvi_tui::ui::{
    CellGrid, CursorShape, KeyModifiers as UiKeyModifiers, MouseButton, MouseEvent, MouseKind,
    UiTheme, is_unsafe_control, render_snapshot_to_grid,
};
use tempfile::tempdir;

struct MockTrashBackend {
    trashed: Arc<Mutex<Vec<PathBuf>>>,
    fail_with: Option<String>,
}

impl MockTrashBackend {
    fn recording() -> (Self, Arc<Mutex<Vec<PathBuf>>>) {
        let log = Arc::new(Mutex::new(Vec::new()));
        (
            Self {
                trashed: Arc::clone(&log),
                fail_with: None,
            },
            log,
        )
    }

    fn failing(msg: &str) -> Self {
        Self {
            trashed: Arc::new(Mutex::new(Vec::new())),
            fail_with: Some(msg.to_owned()),
        }
    }
}

impl TrashBackend for MockTrashBackend {
    fn trash(&self, path: &Path) -> Result<(), String> {
        if let Some(ref err) = self.fail_with {
            return Err(err.clone());
        }
        self.trashed.lock().unwrap().push(path.to_path_buf());
        if path.is_dir() {
            fs::remove_dir_all(path).map_err(|e| e.to_string())
        } else {
            fs::remove_file(path).map_err(|e| e.to_string())
        }
    }
}

struct RecordingRenameHook {
    events: Mutex<Vec<String>>,
    abort_reason: Option<String>,
}

impl RecordingRenameHook {
    fn new(abort_reason: Option<&str>) -> Self {
        Self {
            events: Mutex::new(Vec::new()),
            abort_reason: abort_reason.map(str::to_owned),
        }
    }

    fn events(&self) -> Vec<String> {
        self.events.lock().unwrap().clone()
    }
}

impl FileRenameHook for RecordingRenameHook {
    fn will_rename(&self, old_path: &Path, new_path: &Path) -> Result<(), String> {
        self.events.lock().unwrap().push(format!(
            "will:{}:{}",
            old_path.file_name().unwrap_or_default().to_string_lossy(),
            new_path.file_name().unwrap_or_default().to_string_lossy()
        ));
        if let Some(ref reason) = self.abort_reason {
            Err(reason.clone())
        } else {
            Ok(())
        }
    }

    fn did_rename(&self, old_path: &Path, new_path: &Path) {
        self.events.lock().unwrap().push(format!(
            "did:{}:{}",
            old_path.file_name().unwrap_or_default().to_string_lossy(),
            new_path.file_name().unwrap_or_default().to_string_lossy()
        ));
    }
}

struct StaticBadgeProvider {
    target_name: String,
    badge: FileBadge,
}

impl FileBadgeProvider for StaticBadgeProvider {
    fn badge_for(&self, path: &Path, _is_dir: bool) -> Option<FileBadge> {
        let name = path.file_name()?.to_str()?;
        if name == self.target_name {
            Some(self.badge.clone())
        } else {
            None
        }
    }
}

fn select_name(tree: &mut FileTree, registry: &ruvi_modal::KeymapRegistry, name: &str) {
    let count = tree.visible_paths().len();
    let _ = tree.handle_command(&CommandId::new("file_tree.top"));
    for _ in 0..count {
        if tree
            .selected_path()
            .and_then(|p| p.file_name())
            .is_some_and(|n| n == name)
        {
            return;
        }
        let _ = tree.handle_popup_key(KeyPress::char('j'), registry);
    }
    panic!(
        "entry {name:?} not found in visible tree: {:?}",
        tree.visible_paths()
    );
}

fn type_str(tree: &mut FileTree, text: &str) -> FileTreeOutcome {
    let mut last = FileTreeOutcome::None;
    for ch in text.chars() {
        last = tree.handle_prompt_key(KeyPress::char(ch));
    }
    last
}

#[test]
fn backslash_toggle_close_and_popup_isolation_from_modal_engine() {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join("alpha.rs"), "fn main() {}\n").unwrap();
    fs::write(dir.path().join("beta.rs"), "pub fn hi() {}\n").unwrap();

    let mut editor = EditorState::new();
    editor.open_text("hello world", None);
    let mut modal = ModalEngine::new();
    let float_id = editor.alloc_float_id();

    FileTree::register_keymaps(modal.registry_mut(), float_id);
    let mut tree = FileTree::new(dir.path().to_path_buf(), float_id, false);
    assert_eq!(tree.float_id(), float_id);
    assert_eq!(tree.root(), dir.path());
    assert!(!tree.is_open());

    // Global Normal `\` resolves to `file_tree.toggle`.
    let ctx = ruvi_modal::ScopeContext::new(editor.active_buffer_id());
    let actions = modal.handle_key(KeyPress::char('\\'), &ctx);
    assert_eq!(
        actions,
        vec![Action::Custom(CommandId::new("file_tree.toggle"))]
    );
    let _ = tree.handle_command(&CommandId::new("file_tree.toggle"));
    assert!(tree.is_open());

    // While FileTree is open, Popup key resolution handles `j`, `gg`, `i` (unbound), `2` (unbound)
    // WITHOUT invoking `ModalEngine::handle_key`, keeping ModalEngine mode/count/buffer intact.
    assert_eq!(modal.mode(), Mode::Normal);
    assert_eq!(modal.count(), None);
    assert!(modal.pending_keys().is_empty());

    // Unbound keys inside Popup do not mutate tree or ModalEngine.
    assert_eq!(
        tree.handle_popup_key(KeyPress::char('2'), modal.registry()),
        FileTreeOutcome::None
    );
    assert_eq!(
        tree.handle_popup_key(KeyPress::char('i'), modal.registry()),
        FileTreeOutcome::None
    );
    assert_eq!(
        tree.handle_popup_key(KeyPress::char(':'), modal.registry()),
        FileTreeOutcome::None
    );
    assert_eq!(modal.mode(), Mode::Normal);
    assert_eq!(modal.count(), None);
    assert_eq!(editor.active_buffer().rope().to_string(), "hello world");

    // Verify `Popup` scope precedence over Global Normal bindings (e.g., `d`, `c`, `r`, `x`, `y`).
    let popup_ctx = ctx.with_popup(float_id);
    let resolved_d = modal.registry().resolve(
        &popup_ctx.scopes_in_order(Mode::Normal),
        &[KeyPress::char('d')],
    );
    assert_eq!(
        resolved_d,
        ruvi_modal::KeyResolution::Exact(Action::Custom(CommandId::new("file_tree.delete")))
    );
    let _ = KeyScope::Popup(float_id);

    // Navigation `j`, `k`, `G`, `gg`, and `<CR>` OpenFile
    assert_eq!(
        tree.selected_path().unwrap().file_name().unwrap(),
        "alpha.rs"
    );
    let _ = tree.handle_popup_key(KeyPress::char('j'), modal.registry());
    assert_eq!(
        tree.selected_path().unwrap().file_name().unwrap(),
        "beta.rs"
    );
    let _ = tree.handle_popup_key(KeyPress::char('g'), modal.registry());
    let _ = tree.handle_popup_key(KeyPress::char('g'), modal.registry());
    assert_eq!(
        tree.selected_path().unwrap().file_name().unwrap(),
        "alpha.rs"
    );
    let _ = tree.handle_popup_key(KeyPress::char('G'), modal.registry());
    assert_eq!(
        tree.selected_path().unwrap().file_name().unwrap(),
        "beta.rs"
    );

    let open_outcome = tree.handle_popup_key(
        KeyPress::new(KeyCode::Enter, KeyModifiers::NONE),
        modal.registry(),
    );
    assert_eq!(
        open_outcome,
        FileTreeOutcome::OpenFile(dir.path().join("beta.rs"))
    );

    // `\` / `q` / `<Esc>` close the popup.
    assert_eq!(
        tree.handle_popup_key(KeyPress::char('\\'), modal.registry()),
        FileTreeOutcome::Close
    );
    assert!(!tree.is_open());

    tree.open(None);
    assert!(tree.is_open());
    assert_eq!(
        tree.handle_popup_key(KeyPress::char('q'), modal.registry()),
        FileTreeOutcome::Close
    );
    assert!(!tree.is_open());

    tree.open(None);
    assert_eq!(
        tree.handle_popup_key(
            KeyPress::new(KeyCode::Esc, KeyModifiers::NONE),
            modal.registry(),
        ),
        FileTreeOutcome::Close
    );
    assert!(!tree.is_open());
}

#[test]
fn sorting_hidden_toggle_expand_collapse_and_filter() {
    let dir = tempdir().unwrap();
    fs::create_dir(dir.path().join("zeta")).unwrap();
    fs::create_dir(dir.path().join("Alpha")).unwrap();
    fs::write(dir.path().join("Alpha/nested.txt"), "hi").unwrap();
    fs::write(dir.path().join("beta.rs"), "").unwrap();
    fs::write(dir.path().join("apple.rs"), "").unwrap();
    fs::write(dir.path().join(".env"), "SECRET=1").unwrap();
    fs::create_dir(dir.path().join(".git")).unwrap();

    let mut modal = ModalEngine::new();
    let float_id = FloatId(1);
    FileTree::register_keymaps(modal.registry_mut(), float_id);

    let mut tree = FileTree::new(dir.path().to_path_buf(), float_id, false);
    tree.open(None);

    // Default: dotfiles hidden, directories first, case-insensitive alphabetical.
    let names: Vec<String> = tree
        .visible_paths()
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, vec!["Alpha", "zeta", "apple.rs", "beta.rs"]);

    // `H` toggles hidden dotfiles on (and `.` / `..` never appear).
    let _ = tree.handle_popup_key(KeyPress::char('H'), modal.registry());
    assert!(tree.show_hidden());
    let names_hidden: Vec<String> = tree
        .visible_paths()
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        names_hidden,
        vec![".git", "Alpha", "zeta", ".env", "apple.rs", "beta.rs"]
    );
    assert!(!names_hidden.iter().any(|n| n == "." || n == ".."));

    // Toggle hidden off again.
    let _ = tree.handle_popup_key(KeyPress::char('H'), modal.registry());
    assert!(!tree.show_hidden());

    // Expand `Alpha` with `l`, move to `nested.txt`, then `h` jumps to parent `Alpha`, `h` collapses `Alpha`.
    select_name(&mut tree, modal.registry(), "Alpha");
    let _ = tree.handle_popup_key(KeyPress::char('l'), modal.registry());
    assert!(
        tree.visible_paths()
            .contains(&dir.path().join("Alpha/nested.txt"))
    );

    let _ = tree.handle_popup_key(KeyPress::char('j'), modal.registry());
    assert_eq!(
        tree.selected_path().unwrap(),
        dir.path().join("Alpha/nested.txt")
    );
    let _ = tree.handle_popup_key(KeyPress::char('h'), modal.registry());
    assert_eq!(tree.selected_path().unwrap(), dir.path().join("Alpha"));
    let _ = tree.handle_popup_key(KeyPress::char('h'), modal.registry());
    assert!(
        !tree
            .visible_paths()
            .contains(&dir.path().join("Alpha/nested.txt"))
    );

    // `/` incremental filter: typing "APP" matches "apple.rs", `<CR>` commits, `/` + `<Esc>` clears.
    let _ = tree.handle_popup_key(KeyPress::char('/'), modal.registry());
    assert!(tree.is_prompt_active());
    type_str(&mut tree, "APP");
    assert_eq!(tree.visible_paths(), vec![dir.path().join("apple.rs")]);
    let _ = tree.handle_prompt_key(KeyPress::new(KeyCode::Enter, KeyModifiers::NONE));
    assert!(!tree.is_prompt_active());
    assert_eq!(tree.filter_query(), "APP");
    assert_eq!(tree.visible_paths(), vec![dir.path().join("apple.rs")]);

    let _ = tree.handle_popup_key(KeyPress::char('/'), modal.registry());
    let _ = tree.handle_prompt_key(KeyPress::new(KeyCode::Esc, KeyModifiers::NONE));
    assert!(!tree.is_prompt_active());
    assert_eq!(tree.filter_query(), "");
    assert_eq!(tree.visible_paths().len(), 4);
}

#[test]
fn crud_create_rename_hooks_and_validation() {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join("existing.rs"), "keep me").unwrap();

    let mut modal = ModalEngine::new();
    let float_id = FloatId(2);
    FileTree::register_keymaps(modal.registry_mut(), float_id);

    let mut tree = FileTree::new(dir.path().to_path_buf(), float_id, true);
    tree.open(None);

    // 1. Create nested file via `a`
    let _ = tree.handle_popup_key(KeyPress::char('a'), modal.registry());
    assert!(tree.is_prompt_active());
    type_str(&mut tree, "sub/new_mod.rs");
    let _ = tree.handle_prompt_key(KeyPress::new(KeyCode::Enter, KeyModifiers::NONE));
    assert!(!tree.is_prompt_active());
    assert!(dir.path().join("sub/new_mod.rs").is_file());
    assert_eq!(
        tree.selected_path().unwrap(),
        dir.path().join("sub/new_mod.rs")
    );

    // 2. Create directory via trailing `/`
    select_name(&mut tree, modal.registry(), "existing.rs");
    let _ = tree.handle_popup_key(KeyPress::char('a'), modal.registry());
    type_str(&mut tree, "assets/icons/");
    let _ = tree.handle_prompt_key(KeyPress::new(KeyCode::Enter, KeyModifiers::NONE));
    assert!(dir.path().join("assets/icons").is_dir());

    // 3. Reject path traversal, empty, and existing target (no overwrite)
    let _ = tree.handle_popup_key(KeyPress::char('a'), modal.registry());
    type_str(&mut tree, "../escape.txt");
    let traversal = tree.handle_prompt_key(KeyPress::new(KeyCode::Enter, KeyModifiers::NONE));
    assert!(matches!(traversal, FileTreeOutcome::Message(_)));
    assert!(!dir.path().parent().unwrap().join("escape.txt").exists());

    select_name(&mut tree, modal.registry(), "existing.rs");
    let _ = tree.handle_popup_key(KeyPress::char('a'), modal.registry());
    type_str(&mut tree, "existing.rs");
    let dup = tree.handle_prompt_key(KeyPress::new(KeyCode::Enter, KeyModifiers::NONE));
    assert!(matches!(dup, FileTreeOutcome::Message(_)));
    assert_eq!(
        fs::read_to_string(dir.path().join("existing.rs")).unwrap(),
        "keep me"
    );

    // 4. Rename with FileRenameHook: abort when `will_rename` returns Err
    let abort_hook = Arc::new(RecordingRenameHook::new(Some("LSP refused rename")));
    tree.register_rename_hook(abort_hook.clone());
    select_name(&mut tree, modal.registry(), "existing.rs");
    let _ = tree.handle_popup_key(KeyPress::char('r'), modal.registry());
    // Clear pre-filled name via <C-u>
    let _ = tree.handle_prompt_key(KeyPress::ctrl('u'));
    type_str(&mut tree, "renamed.rs");
    let aborted = tree.handle_prompt_key(KeyPress::new(KeyCode::Enter, KeyModifiers::NONE));
    assert_eq!(
        aborted,
        FileTreeOutcome::Message("LSP refused rename".to_owned())
    );
    assert!(dir.path().join("existing.rs").exists());
    assert!(!dir.path().join("renamed.rs").exists());
    assert_eq!(abort_hook.events(), vec!["will:existing.rs:renamed.rs"]);

    // 5. Rename succeeds when hook approves
    let mut tree2 = FileTree::new(dir.path().to_path_buf(), float_id, true);
    let ok_hook = Arc::new(RecordingRenameHook::new(None));
    tree2.register_rename_hook(ok_hook.clone());
    tree2.open(None);
    select_name(&mut tree2, modal.registry(), "existing.rs");
    let _ = tree2.handle_popup_key(KeyPress::char('r'), modal.registry());
    let _ = tree2.handle_prompt_key(KeyPress::ctrl('u'));
    type_str(&mut tree2, "renamed.rs");
    let renamed = tree2.handle_prompt_key(KeyPress::new(KeyCode::Enter, KeyModifiers::NONE));
    assert_eq!(
        renamed,
        FileTreeOutcome::Renamed {
            old_path: dir.path().join("existing.rs"),
            new_path: dir.path().join("renamed.rs"),
        }
    );
    assert!(!dir.path().join("existing.rs").exists());
    assert!(dir.path().join("renamed.rs").exists());
    assert_eq!(
        ok_hook.events(),
        vec!["will:existing.rs:renamed.rs", "did:existing.rs:renamed.rs"]
    );
}

#[test]
fn crud_copy_cut_paste_yank_and_self_copy_rejection() {
    let dir = tempdir().unwrap();
    fs::create_dir_all(dir.path().join("src_dir/inner")).unwrap();
    fs::write(dir.path().join("src_dir/inner/mod.rs"), "pub fn x() {}\n").unwrap();
    fs::create_dir(dir.path().join("dest_dir")).unwrap();
    fs::write(dir.path().join("root.txt"), "root").unwrap();

    let mut modal = ModalEngine::new();
    let float_id = FloatId(3);
    FileTree::register_keymaps(modal.registry_mut(), float_id);

    let mut tree = FileTree::new(dir.path().to_path_buf(), float_id, false);
    let hook = Arc::new(RecordingRenameHook::new(None));
    tree.register_rename_hook(hook.clone());
    tree.open(None);

    // Yank path `y`
    select_name(&mut tree, modal.registry(), "root.txt");
    let yank = tree.handle_popup_key(KeyPress::char('y'), modal.registry());
    assert_eq!(
        yank,
        FileTreeOutcome::YankPath(dir.path().join("root.txt").to_string_lossy().into_owned())
    );

    // Copy directory `src_dir`, reject pasting into itself or a descendant
    select_name(&mut tree, modal.registry(), "src_dir");
    let _ = tree.handle_popup_key(KeyPress::char('c'), modal.registry());
    let self_paste = tree.handle_popup_key(KeyPress::char('p'), modal.registry());
    assert!(matches!(self_paste, FileTreeOutcome::Message(ref m) if m.contains("itself")));

    // Expand `src_dir` and try pasting into its descendant `inner`
    let _ = tree.handle_popup_key(KeyPress::char('l'), modal.registry());
    select_name(&mut tree, modal.registry(), "inner");
    let desc_paste = tree.handle_popup_key(KeyPress::char('p'), modal.registry());
    assert!(matches!(desc_paste, FileTreeOutcome::Message(ref m) if m.contains("descendant")));

    // Paste copied `src_dir` into `dest_dir` recursively
    select_name(&mut tree, modal.registry(), "dest_dir");
    let _ = tree.handle_popup_key(KeyPress::char('p'), modal.registry());
    assert!(dir.path().join("dest_dir/src_dir/inner/mod.rs").is_file());
    assert!(dir.path().join("src_dir/inner/mod.rs").is_file());

    // Cut `root.txt` and paste into `dest_dir` -> fires rename hooks & emits Renamed
    select_name(&mut tree, modal.registry(), "root.txt");
    let _ = tree.handle_popup_key(KeyPress::char('x'), modal.registry());
    select_name(&mut tree, modal.registry(), "dest_dir");
    let moved = tree.handle_popup_key(KeyPress::char('p'), modal.registry());
    assert_eq!(
        moved,
        FileTreeOutcome::Renamed {
            old_path: dir.path().join("root.txt"),
            new_path: dir.path().join("dest_dir/root.txt"),
        }
    );
    assert!(!dir.path().join("root.txt").exists());
    assert!(dir.path().join("dest_dir/root.txt").is_file());
    assert_eq!(
        hook.events(),
        vec!["will:root.txt:root.txt", "did:root.txt:root.txt"]
    );
}

#[test]
fn delete_uses_mock_trash_backend_and_handles_cancel_and_errors() {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join("keep.txt"), "safe").unwrap();
    fs::write(dir.path().join("remove.txt"), "bye").unwrap();

    let mut modal = ModalEngine::new();
    let float_id = FloatId(4);
    FileTree::register_keymaps(modal.registry_mut(), float_id);

    let (mock_trash, trashed_log) = MockTrashBackend::recording();
    let mut tree = FileTree::new(dir.path().to_path_buf(), float_id, false);
    tree.set_trash_backend(Box::new(mock_trash));
    tree.open(None);

    // `d` then `n` cancels without deleting
    select_name(&mut tree, modal.registry(), "keep.txt");
    let _ = tree.handle_popup_key(KeyPress::char('d'), modal.registry());
    assert!(tree.is_prompt_active());
    let _ = tree.handle_prompt_key(KeyPress::char('n'));
    assert!(!tree.is_prompt_active());
    assert!(dir.path().join("keep.txt").exists());
    assert!(trashed_log.lock().unwrap().is_empty());

    // `d` then `y` deletes via TrashBackend
    select_name(&mut tree, modal.registry(), "remove.txt");
    let _ = tree.handle_popup_key(KeyPress::char('d'), modal.registry());
    let deleted = tree.handle_prompt_key(KeyPress::char('y'));
    assert_eq!(
        deleted,
        FileTreeOutcome::Deleted(dir.path().join("remove.txt"))
    );
    assert!(!dir.path().join("remove.txt").exists());
    assert_eq!(
        trashed_log.lock().unwrap().as_slice(),
        &[dir.path().join("remove.txt")]
    );

    // Failing TrashBackend reports error cleanly and never falls back to destructive deletion
    tree.set_trash_backend(Box::new(MockTrashBackend::failing(
        "trash daemon unavailable",
    )));
    select_name(&mut tree, modal.registry(), "keep.txt");
    let _ = tree.handle_popup_key(KeyPress::char('d'), modal.registry());
    let err_outcome = tree.handle_prompt_key(KeyPress::new(KeyCode::Enter, KeyModifiers::NONE));
    assert!(matches!(
        err_outcome,
        FileTreeOutcome::Message(ref m) if m.contains("trash daemon unavailable")
    ));
    assert!(
        tree.status_message()
            .is_some_and(|m| m.contains("trash daemon unavailable"))
    );
    assert!(dir.path().join("keep.txt").exists());
}

#[cfg(target_os = "linux")]
#[test]
fn os_trash_backend_deletes_into_isolated_xdg_trash() {
    if let (Some(target), Some(xdg)) = (
        std::env::var_os("RUVI_OS_TRASH_TARGET"),
        std::env::var_os("RUVI_OS_TRASH_XDG"),
    ) {
        let target_path = PathBuf::from(target);
        let root = target_path.parent().unwrap().to_path_buf();
        let mut modal = ModalEngine::new();
        let float_id = FloatId(99);
        FileTree::register_keymaps(modal.registry_mut(), float_id);

        let mut tree = FileTree::new(root, float_id, false);
        tree.open(None);
        select_name(&mut tree, modal.registry(), "trash_me.txt");
        let _ = tree.handle_popup_key(KeyPress::char('d'), modal.registry());
        let outcome = tree.handle_prompt_key(KeyPress::char('y'));
        assert_eq!(outcome, FileTreeOutcome::Deleted(target_path.clone()));
        assert!(!target_path.exists());

        let trash_files = PathBuf::from(xdg).join("Trash/files");
        let trashed_entries: Vec<_> = fs::read_dir(&trash_files)
            .expect("Trash/files should exist")
            .filter_map(Result::ok)
            .collect();
        assert!(
            trashed_entries
                .iter()
                .any(|e| e.file_name().to_string_lossy().contains("trash_me")),
            "expected trashed file in {}",
            trash_files.display()
        );
        return;
    }

    let dir = tempdir().unwrap();
    let xdg_data_home = dir.path().join("xdg_data");
    fs::create_dir_all(&xdg_data_home).unwrap();
    let workspace = dir.path().join("ws");
    fs::create_dir_all(&workspace).unwrap();
    let target = workspace.join("trash_me.txt");
    fs::write(&target, "trashed content").unwrap();

    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .arg("--exact")
        .arg("os_trash_backend_deletes_into_isolated_xdg_trash")
        .env("XDG_DATA_HOME", &xdg_data_home)
        .env("RUVI_OS_TRASH_TARGET", &target)
        .env("RUVI_OS_TRASH_XDG", &xdg_data_home)
        .status()
        .expect("spawn isolated XDG trash child test");
    assert!(status.success());
}

#[test]
fn badge_priority_rendering_and_control_bidi_sanitization_in_cell_grid() {
    let dir = tempdir().unwrap();
    fs::create_dir(dir.path().join("src")).unwrap();
    let clean_name = "main.rs";
    let evil_name = "evil_\x1b[31m\u{009B}2J\u{202E}txt.rs";
    fs::write(dir.path().join(clean_name), "").unwrap();
    fs::write(dir.path().join(evil_name), "").unwrap();

    let mut tree = FileTree::new(dir.path().to_path_buf(), FloatId(10), false);
    // Low-priority Git badge vs high-priority DiagError badge on `main.rs`
    tree.register_badge_provider(Arc::new(StaticBadgeProvider {
        target_name: clean_name.to_owned(),
        badge: FileBadge {
            symbol: CompactString::const_new("M"),
            kind: FileBadgeKind::GitModified,
            priority: 10,
        },
    }));
    tree.register_badge_provider(Arc::new(StaticBadgeProvider {
        target_name: clean_name.to_owned(),
        badge: FileBadge {
            symbol: CompactString::const_new("E\x1b[31m"),
            kind: FileBadgeKind::DiagError,
            priority: 90,
        },
    }));
    tree.open(None);

    // Check FloatSnapshot compatibility with EditorState::set_floats + render_snapshot_to_grid
    let mut editor = EditorState::new();
    let snap_float = tree.to_float_snapshot(80, 24);
    assert_eq!(snap_float.width, 56); // 80 * 70 / 100 = 56 in 30..=64
    assert_eq!(snap_float.height, 18); // 24 * 75 / 100 = 18 in 10..=20
    editor.set_floats(vec![snap_float]);
    let render_snap = editor.render_snapshot("NORMAL", None, None);
    let theme = UiTheme::default();
    let mut grid = CellGrid::new(80, 24);
    render_snapshot_to_grid(&render_snap, &mut grid, &theme);

    // Direct FileTree::render_into_grid: cursor hidden when browsing
    let mut direct_grid = CellGrid::new(80, 24);
    tree.render_into_grid(&mut direct_grid, &theme);
    assert_eq!(direct_grid.cursor_pos(), None);
    assert_eq!(direct_grid.cursor_shape(), CursorShape::Block);

    for r in 0..direct_grid.height() {
        let row_str = direct_grid.row_text(r);
        assert!(
            !row_str.chars().any(is_unsafe_control),
            "rendered row {r} contained unsafe control/BiDi character: {row_str:?}"
        );
    }
    for cell in direct_grid.cells() {
        let g = direct_grid.resolve_grapheme(&cell.grapheme);
        assert!(
            !g.chars().any(is_unsafe_control),
            "rendered cell contained unsafe control/BiDi character: {g:?}"
        );
    }
    let full_text = direct_grid.snapshot_text();
    // Ensure sanitized filename appears without raw escape/BiDi bytes
    assert!(full_text.contains("evil_<U+001B>[31m<U+009B>2J<U+202E>txt.rs"));
    // Ensure highest-priority badge (escaped "E<U+001B>[31m") wins over lower-priority "M"
    assert!(full_text.contains("E<U+001B>[31m"));
    assert!(
        !full_text
            .lines()
            .any(|l| l.contains("main.rs") && l.trim_end().ends_with('M'))
    );

    // Verify Bar cursor placement when prompt is active
    let _ = tree.handle_command(&CommandId::new("file_tree.create"));
    assert!(tree.is_prompt_active());
    let _ = type_str(&mut tree, "foo");
    tree.render_into_grid(&mut direct_grid, &theme);
    assert!(direct_grid.cursor_pos().is_some());
    assert_eq!(direct_grid.cursor_shape(), CursorShape::Bar);
    let _ = tree.handle_prompt_key(KeyPress::new(KeyCode::Esc, KeyModifiers::NONE));

    // Verify Nerd Font mode + scrolling + Filter bar cursor
    let nerd_dir = tempdir().unwrap();
    for i in 0..25 {
        fs::write(nerd_dir.path().join(format!("file_{i:02}.rs")), "").unwrap();
    }
    let mut nerd_tree = FileTree::new(nerd_dir.path().to_path_buf(), FloatId(11), true);
    nerd_tree.open(None);
    let _ = nerd_tree.handle_command(&CommandId::new("file_tree.bottom"));
    let mut nerd_grid = CellGrid::new(80, 20);
    nerd_tree.render_into_grid(&mut nerd_grid, &theme);
    let nerd_text = nerd_grid.snapshot_text();
    assert!(nerd_text.contains("file_24.rs"));
    assert!(!nerd_text.contains("file_00.rs"));

    let _ = nerd_tree.handle_command(&CommandId::new("file_tree.filter"));
    let _ = type_str(&mut nerd_tree, "24");
    nerd_tree.render_into_grid(&mut nerd_grid, &theme);
    assert_eq!(nerd_grid.cursor_shape(), CursorShape::Bar);
    assert!(nerd_grid.cursor_pos().is_some());
}

#[test]
fn wide_graphemes_combining_marks_and_prompt_cursor_display_width() {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join("🦀a.rs"), "").unwrap();
    fs::write(dir.path().join("界b.txt"), "").unwrap();
    fs::write(dir.path().join("cafe\u{0301}z.rs"), "").unwrap();

    let mut tree = FileTree::new(dir.path().to_path_buf(), FloatId(21), false);
    tree.register_badge_provider(Arc::new(StaticBadgeProvider {
        target_name: "🦀a.rs".to_owned(),
        badge: FileBadge {
            symbol: CompactString::const_new("M"),
            kind: FileBadgeKind::GitModified,
            priority: 50,
        },
    }));
    tree.open(None);

    let theme = UiTheme::default();
    let mut grid = CellGrid::new(80, 24);
    tree.render_into_grid(&mut grid, &theme);

    let find_cell = |needle: &str| -> (u16, u16) {
        for r in 0..grid.height() {
            for c in 0..grid.width() {
                if let Some(cell) = grid.get(r, c)
                    && !cell.is_continuation
                    && grid.resolve_grapheme(&cell.grapheme) == needle
                {
                    return (r, c);
                }
            }
        }
        panic!(
            "expected grapheme {needle:?} in rendered grid:\n{}",
            grid.snapshot_text()
        );
    };

    let (crab_row, crab_col) = find_cell("🦀");
    assert!(grid.get(crab_row, crab_col + 1).unwrap().is_continuation);
    assert_eq!(
        grid.resolve_grapheme(&grid.get(crab_row, crab_col + 2).unwrap().grapheme),
        "a"
    );
    assert!(grid.row_text(crab_row).contains("M│"));

    let (cjk_row, cjk_col) = find_cell("界");
    assert!(grid.get(cjk_row, cjk_col + 1).unwrap().is_continuation);
    assert_eq!(
        grid.resolve_grapheme(&grid.get(cjk_row, cjk_col + 2).unwrap().grapheme),
        "b"
    );

    let (accent_row, accent_col) = find_cell("e\u{0301}");
    assert_eq!(
        grid.resolve_grapheme(&grid.get(accent_row, accent_col + 1).unwrap().grapheme),
        "z"
    );

    // Wide grapheme in prompt advances Bar cursor by 2 display columns.
    let _ = tree.handle_command(&CommandId::new("file_tree.create"));
    let _ = type_str(&mut tree, "a");
    tree.render_into_grid(&mut grid, &theme);
    let (_, ascii_col) = grid.cursor_pos().expect("prompt cursor after ASCII");

    let _ = tree.handle_prompt_key(KeyPress::ctrl('u'));
    let _ = type_str(&mut tree, "🦀");
    tree.render_into_grid(&mut grid, &theme);
    let (_, wide_col) = grid.cursor_pos().expect("prompt cursor after wide emoji");
    assert_eq!(wide_col, ascii_col + 1);
    assert_eq!(grid.cursor_shape(), CursorShape::Bar);

    // FloatSnapshot badge alignment matches display width
    let snap = tree.to_float_snapshot(80, 24);
    let crab_line = snap.lines.iter().find(|l| l.contains("🦀a.rs")).unwrap();
    assert!(crab_line.ends_with(" M"));
}

fn mouse(kind: MouseKind, column: u16, row: u16) -> MouseEvent {
    MouseEvent {
        kind,
        column,
        row,
        modifiers: UiKeyModifiers::NONE,
    }
}

/// Screen row of the entry named `name` in an 80x24 grid, found from the rendered popup
/// so the test follows the real drawing geometry.
fn rendered_row_of(tree: &FileTree, name: &str) -> u16 {
    let mut grid = CellGrid::new(80, 24);
    tree.render_into_grid(&mut grid, &UiTheme::default());
    for row in 0..24u16 {
        let line: String = (0..80u16)
            .filter_map(|c| {
                grid.get(row, c)
                    .map(|cell| grid.resolve_grapheme(&cell.grapheme).to_string())
            })
            .collect();
        if line.contains(name) {
            return row;
        }
    }
    panic!("entry {name:?} not rendered");
}

#[test]
fn mouse_left_click_opens_files_and_toggles_folders() {
    let dir = tempdir().unwrap();
    fs::create_dir(dir.path().join("subdir")).unwrap();
    fs::write(dir.path().join("subdir/inner.rs"), "").unwrap();
    fs::write(dir.path().join("alpha.rs"), "").unwrap();

    let mut tree = FileTree::new(dir.path().to_path_buf(), FloatId(1), false);
    tree.open(None);

    // Popup on 80x24 spans cols 12..68; entry text starts at col 13.
    let row = rendered_row_of(&tree, "subdir");
    assert_eq!(
        tree.handle_mouse(mouse(MouseKind::Down(MouseButton::Left), 20, row), 80, 24),
        Some(FileTreeOutcome::None)
    );
    assert!(
        tree.visible_paths()
            .contains(&dir.path().join("subdir/inner.rs"))
    );

    // Clicking the folder again collapses it.
    let _ = tree.handle_mouse(mouse(MouseKind::Down(MouseButton::Left), 20, row), 80, 24);
    assert!(
        !tree
            .visible_paths()
            .contains(&dir.path().join("subdir/inner.rs"))
    );

    let row = rendered_row_of(&tree, "alpha.rs");
    assert_eq!(
        tree.handle_mouse(mouse(MouseKind::Down(MouseButton::Left), 20, row), 80, 24),
        Some(FileTreeOutcome::OpenFile(dir.path().join("alpha.rs")))
    );
}

#[test]
fn mouse_right_click_selects_and_shows_actions_and_outside_click_closes() {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join("alpha.rs"), "").unwrap();
    fs::write(dir.path().join("beta.rs"), "").unwrap();

    let mut tree = FileTree::new(dir.path().to_path_buf(), FloatId(1), false);
    tree.open(None);
    assert_eq!(
        tree.selected_path(),
        Some(dir.path().join("alpha.rs").as_path())
    );

    let row = rendered_row_of(&tree, "beta.rs");
    let outcome = tree.handle_mouse(mouse(MouseKind::Down(MouseButton::Right), 20, row), 80, 24);
    assert!(matches!(outcome, Some(FileTreeOutcome::Message(ref m)) if m.contains("r:rename")));
    assert_eq!(
        tree.selected_path(),
        Some(dir.path().join("beta.rs").as_path())
    );
    assert!(tree.is_open());

    // Clicking the border or an empty row does nothing.
    assert_eq!(
        tree.handle_mouse(mouse(MouseKind::Down(MouseButton::Left), 12, row), 80, 24),
        None
    );
    assert_eq!(
        tree.handle_mouse(
            mouse(MouseKind::Down(MouseButton::Left), 20, row + 5),
            80,
            24
        ),
        None
    );

    // Wheel moves the selection; a click outside the popup closes the tree.
    assert_eq!(
        tree.handle_mouse(mouse(MouseKind::ScrollUp, 20, row), 80, 24),
        Some(FileTreeOutcome::None)
    );
    assert_eq!(
        tree.selected_path(),
        Some(dir.path().join("alpha.rs").as_path())
    );
    assert_eq!(
        tree.handle_mouse(mouse(MouseKind::Down(MouseButton::Left), 2, 1), 80, 24),
        Some(FileTreeOutcome::Close)
    );
    assert!(!tree.is_open());
}

#[test]
fn mouse_click_on_scrolled_list_hits_the_drawn_entry() {
    let dir = tempdir().unwrap();
    for i in 0..40 {
        fs::write(dir.path().join(format!("file_{i:02}.rs")), "").unwrap();
    }
    let mut tree = FileTree::new(dir.path().to_path_buf(), FloatId(1), false);
    tree.open(None);
    let _ = tree.handle_command(&CommandId::new("file_tree.bottom"));

    let row = rendered_row_of(&tree, "file_30.rs");
    assert_eq!(
        tree.handle_mouse(mouse(MouseKind::Down(MouseButton::Left), 20, row), 80, 24),
        Some(FileTreeOutcome::OpenFile(dir.path().join("file_30.rs")))
    );
    // The list did not jump: the same entry is still drawn on the same row.
    assert_eq!(rendered_row_of(&tree, "file_30.rs"), row);
}
