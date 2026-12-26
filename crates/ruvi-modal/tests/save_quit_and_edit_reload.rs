#![forbid(unsafe_code)]
//! Regression tests for unified save-quit guards, `:confirm` on save-quit, and no-argument `:e`.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use ruvi_core::coords::ByteIdx;
use ruvi_core::editor::EditorState;
use ruvi_core::io::IoError;
use ruvi_core::tx::{ChangeSet, Edit, Transaction, TxOrigin};
use ruvi_modal::{Action, DispatchOutcome, KeySequence, ModalEngine, ModalError, ScopeContext};

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(prefix: &str) -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(1);
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "ruvi_modal_save_quit_{prefix}_{}_{id}",
            std::process::id()
        ));
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn feed_keys(
    engine: &mut ModalEngine,
    editor: &mut EditorState,
    keys: &str,
) -> Result<DispatchOutcome, ModalError> {
    let seq = KeySequence::parse(keys).expect("valid Vim key notation");
    let mut last = Ok(DispatchOutcome::Continue);
    for &kp in seq.as_slice() {
        let ctx = ScopeContext::new(editor.active_buffer_id());
        for action in engine.handle_key(kp, &ctx) {
            last = engine.execute_action(action, editor);
        }
    }
    last
}

#[test]
fn save_quit_commands_close_split_instead_of_exiting() {
    for (idx, cmd) in [":wq<CR>", ":wq!<CR>", ":x<CR>", ":x!<CR>"]
        .into_iter()
        .enumerate()
    {
        let dir = TempDir::new(&format!("split_{idx}"));
        let f1 = dir.path().join("one.txt");
        let f2 = dir.path().join("two.txt");
        fs::write(&f1, "one").unwrap();
        fs::write(&f2, "two").unwrap();

        let mut engine = ModalEngine::new();
        let mut editor = EditorState::new();
        editor.open_file(&f1).unwrap();
        feed_keys(
            &mut engine,
            &mut editor,
            &format!(":split {}<CR>", f2.display()),
        )
        .unwrap();
        assert_eq!(editor.active_tab_window_count(), 2);

        let outcome = feed_keys(&mut engine, &mut editor, &format!("A!<Esc>{cmd}")).unwrap();
        assert_eq!(outcome, DispatchOutcome::Continue, "cmd={cmd}");
        assert_eq!(editor.active_tab_window_count(), 1, "cmd={cmd}");
        assert_eq!(fs::read_to_string(&f2).unwrap(), "two!", "cmd={cmd}");
    }

    // `Action::WriteQuit` (ZZ dispatch path) also closes only the active split.
    let dir = TempDir::new("split_action");
    let f1 = dir.path().join("one.txt");
    let f2 = dir.path().join("two.txt");
    fs::write(&f1, "one").unwrap();
    fs::write(&f2, "two").unwrap();
    let mut engine = ModalEngine::new();
    let mut editor = EditorState::new();
    editor.open_file(&f1).unwrap();
    feed_keys(
        &mut engine,
        &mut editor,
        &format!(":split {}<CR>A!<Esc>", f2.display()),
    )
    .unwrap();
    assert_eq!(editor.active_tab_window_count(), 2);
    let outcome = engine
        .execute_action(Action::WriteQuit, &mut editor)
        .unwrap();
    assert_eq!(outcome, DispatchOutcome::Continue);
    assert_eq!(editor.active_tab_window_count(), 1);
    assert_eq!(fs::read_to_string(&f2).unwrap(), "two!");

    // Save error on unnamed buffer must return before closing the split.
    let mut engine = ModalEngine::new();
    let mut editor = EditorState::new();
    editor.open_text("base", None);
    feed_keys(&mut engine, &mut editor, ":split<CR>").unwrap();
    assert_eq!(editor.active_tab_window_count(), 2);
    let err = feed_keys(&mut engine, &mut editor, "A!<Esc>:wq<CR>");
    assert!(matches!(err, Err(ModalError::Io(IoError::NoFileName))));
    assert_eq!(editor.active_tab_window_count(), 2);
}

/// Leaves `path` changed in a buffer no window shows, as a rename does until
/// its tab opens.
fn change_hidden(editor: &mut EditorState, path: &Path) {
    let id = editor.open_file_hidden(path).unwrap();
    let rope = editor.buffer(id).unwrap().rope();
    let end = ByteIdx(rope.len_bytes());
    let changes = ChangeSet::single(Edit::new(end, end, "*"), rope).unwrap();
    let tx = Transaction::new(changes, None, None, None, TxOrigin::User);
    editor.commit_buffer(id, tx).unwrap();
}

#[test]
fn save_quit_commands_guard_hidden_dirty_buffers() {
    let commands = [":wq<CR>", ":wq!<CR>", ":x<CR>", ":x!<CR>"];
    for cmd in commands.map(Some).into_iter().chain([None]) {
        let dir = TempDir::new("dirty");
        let f1 = dir.path().join("hidden.txt");
        let f2 = dir.path().join("active.txt");
        fs::write(&f1, "hidden").unwrap();
        fs::write(&f2, "active").unwrap();

        let mut engine = ModalEngine::new();
        let mut editor = EditorState::new();
        editor.open_file(&f2).unwrap();
        change_hidden(&mut editor, &f1);
        feed_keys(&mut engine, &mut editor, "A!<Esc>").unwrap();
        let res = match cmd {
            Some(cmd) => feed_keys(&mut engine, &mut editor, cmd),
            None => engine.execute_action(Action::WriteQuit, &mut editor),
        };
        assert!(
            matches!(res, Err(ModalError::DirtyBuffer)),
            "expected DirtyBuffer for cmd={cmd:?}, got {res:?}"
        );
        assert_eq!(fs::read_to_string(&f2).unwrap(), "active!", "cmd={cmd:?}");
        assert_eq!(fs::read_to_string(&f1).unwrap(), "hidden", "cmd={cmd:?}");
    }
}

/// `:wq` in one tab saves and closes only its file; the others keep theirs.
#[test]
fn save_quit_closes_only_its_own_tab() {
    let dir = TempDir::new("own_tab");
    let f1 = dir.path().join("other.txt");
    let f2 = dir.path().join("active.txt");
    fs::write(&f1, "other").unwrap();
    fs::write(&f2, "active").unwrap();
    let mut engine = ModalEngine::new();
    let mut editor = EditorState::new();
    let other = editor.open_file(&f1).unwrap();
    feed_keys(&mut engine, &mut editor, "A*<Esc>").unwrap();
    editor.open_file(&f2).unwrap();
    feed_keys(&mut engine, &mut editor, "A!<Esc>:wq<CR>").unwrap();
    assert_eq!(fs::read_to_string(&f2).unwrap(), "active!");
    assert_eq!(fs::read_to_string(&f1).unwrap(), "other");
    assert_eq!(editor.active_buffer_id(), other);
    assert!(editor.active_buffer().is_dirty());
}

#[test]
fn save_quit_commands_prompt_with_confirm_on_ex_and_confirm_prefix() {
    let cases = [
        (true, ":wq<CR>", "s", DispatchOutcome::Quit, "hidden*"),
        (true, ":x<CR>", "d", DispatchOutcome::Quit, "hidden"),
        (
            false,
            ":confirm wq<CR>",
            "s",
            DispatchOutcome::Quit,
            "hidden*",
        ),
        (
            false,
            ":confirm x<CR>",
            "d",
            DispatchOutcome::Quit,
            "hidden",
        ),
        (
            false,
            ":confirm wq<CR>",
            "c",
            DispatchOutcome::Continue,
            "hidden",
        ),
    ];

    for (idx, (confirm_on_ex, cmd, choice, expected_outcome, expected_hidden)) in
        cases.into_iter().enumerate()
    {
        let dir = TempDir::new(&format!("confirm_{idx}"));
        let f1 = dir.path().join("hidden.txt");
        let f2 = dir.path().join("active.txt");
        fs::write(&f1, "hidden").unwrap();
        fs::write(&f2, "active").unwrap();

        let mut engine = ModalEngine::new();
        engine.set_confirm_on_ex(confirm_on_ex);
        let mut editor = EditorState::new();
        editor.open_file(&f2).unwrap();
        change_hidden(&mut editor, &f1);

        let prompt_outcome = feed_keys(&mut engine, &mut editor, &format!("A!<Esc>{cmd}")).unwrap();
        assert_eq!(prompt_outcome, DispatchOutcome::Continue);
        assert!(editor.confirm_prompt().is_some(), "case {idx}");
        assert_eq!(fs::read_to_string(&f2).unwrap(), "active!", "case {idx}");

        let final_outcome = feed_keys(&mut engine, &mut editor, choice).unwrap();
        assert_eq!(final_outcome, expected_outcome, "case {idx}");
        assert_eq!(
            fs::read_to_string(&f1).unwrap(),
            expected_hidden,
            "case {idx}"
        );
        assert_eq!(engine.confirm_on_ex(), confirm_on_ex, "case {idx}");
    }

    // `:confirm wq` on an unnamed buffer returns NoFileName before prompting.
    let dir = TempDir::new("confirm_wq_unnamed");
    let f1 = dir.path().join("hidden.txt");
    fs::write(&f1, "hidden").unwrap();
    let mut engine = ModalEngine::new();
    let mut editor = EditorState::new();
    change_hidden(&mut editor, &f1);
    editor.open_text("unnamed", None);
    let err = feed_keys(&mut engine, &mut editor, "A!<Esc>:confirm wq<CR>");
    assert!(matches!(err, Err(ModalError::Io(IoError::NoFileName))));
    assert!(editor.confirm_prompt().is_none());
}

#[test]
fn empty_edit_reloads_clean_buffer_and_guards_dirty_or_unnamed() {
    let dir = TempDir::new("empty_edit_reload");
    let path = dir.path().join("doc.txt");
    fs::write(&path, "v1").unwrap();

    let mut engine = ModalEngine::new();
    let mut editor = EditorState::new();
    editor.open_file(&path).unwrap();

    // Clean buffer reloads updated disk contents on `:e`.
    fs::write(&path, "v2").unwrap();
    let outcome = feed_keys(&mut engine, &mut editor, ":e<CR>").unwrap();
    assert_eq!(outcome, DispatchOutcome::Continue);
    assert_eq!(editor.active_buffer().rope().to_string(), "v2");

    // Dirty buffer rejects `:e` when confirm_on_ex is false.
    feed_keys(&mut engine, &mut editor, "A!<Esc>").unwrap();
    fs::write(&path, "v3").unwrap();
    let err = feed_keys(&mut engine, &mut editor, ":e<CR>");
    assert!(matches!(err, Err(ModalError::DirtyBuffer)));
    assert_eq!(editor.active_buffer().rope().to_string(), "v2!");

    // Dirty buffer prompts when confirm_on_ex is true; discarding reloads from disk.
    engine.set_confirm_on_ex(true);
    let prompt_outcome = feed_keys(&mut engine, &mut editor, ":e<CR>").unwrap();
    assert_eq!(prompt_outcome, DispatchOutcome::Continue);
    assert!(editor.confirm_prompt().is_some());
    let discard_outcome = feed_keys(&mut engine, &mut editor, "d").unwrap();
    assert_eq!(discard_outcome, DispatchOutcome::Continue);
    assert_eq!(editor.active_buffer().rope().to_string(), "v3");

    // Clean unnamed buffer is a safe no-op on `:e`.
    let mut unnamed_engine = ModalEngine::new();
    let mut unnamed_editor = EditorState::new();
    unnamed_editor.open_text("scratch", None);
    let noop = feed_keys(&mut unnamed_engine, &mut unnamed_editor, ":e<CR>").unwrap();
    assert_eq!(noop, DispatchOutcome::Continue);
    assert_eq!(unnamed_editor.active_buffer().rope().to_string(), "scratch");
}
