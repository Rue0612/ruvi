//! The keys that stage, reset and preview Git changes (`:help git-signs`).

use ruvi_core::editor::diagnostics::FloatMode;
use ruvi_core::editor::{EditorState, VisualSelectionSnapshot};
use ruvi_core::git_signs::{DiffBase, GitPick, GitSignsWorker};
use ruvi_modal::keymap_spec::DefaultBinding;
use ruvi_modal::{Action, ModalEngine};

use crate::RuntimeServices;
use crate::config::{GitSignsConfig, RuviConfig};
use crate::features::FileTree;

const STAGE_HUNK: &str = "git.stage_hunk";
const STAGE_BUFFER: &str = "git.stage_buffer";
const UNDO_STAGE: &str = "git.undo_stage";
const RESET_HUNK: &str = "git.reset_hunk";
const RESET_BUFFER: &str = "git.reset_buffer";
const PREVIEW_HUNK: &str = "git.preview_hunk";
const BLAME_LINE: &str = "git.blame_line";
const TOGGLE_LINE_BLAME: &str = "git.toggle_line_blame";
const DIFF_INDEX: &str = "git.diff_index";
const DIFF_HEAD: &str = "git.diff_head";

const fn key(
    context: &'static str,
    keys: &'static str,
    action: &'static str,
    desc: &'static str,
) -> DefaultBinding {
    DefaultBinding {
        context,
        keys,
        action,
        desc,
    }
}

/// Default keys, those of Rue's gitsigns.nvim under `<leader>g`.
pub(crate) const KEYS: &[DefaultBinding] = &[
    key("normal", "<leader>gs", STAGE_HUNK, "[G]it [S]tage hunk"),
    key("visual", "<leader>gs", STAGE_HUNK, "[G]it [S]tage lines"),
    key("normal", "<leader>gS", STAGE_BUFFER, "[G]it [S]tage buffer"),
    key("normal", "<leader>gu", UNDO_STAGE, "[G]it [U]ndo stage"),
    key("normal", "<leader>gr", RESET_HUNK, "[G]it [R]eset hunk"),
    key("visual", "<leader>gr", RESET_HUNK, "[G]it [R]eset lines"),
    key("normal", "<leader>gR", RESET_BUFFER, "[G]it [R]eset buffer"),
    key("normal", "<leader>gp", PREVIEW_HUNK, "[G]it [P]review hunk"),
    key("normal", "<leader>gb", BLAME_LINE, "[G]it [B]lame line"),
    key(
        "normal",
        "<leader>ub",
        TOGGLE_LINE_BLAME,
        "[U]I toggle line [B]lame",
    ),
    key(
        "normal",
        "<leader>gd",
        DIFF_INDEX,
        "[G]it [D]iff against index",
    ),
    key(
        "normal",
        "<leader>gD",
        DIFF_HEAD,
        "[G]it [D]iff against last commit",
    ),
];
/// Which-key name of the keys.
pub(crate) const GROUPS: &[(&str, &str)] = &[("<leader>g", "[G]it")];

/// Told when the signs are turned off, and with them these keys.
const SIGNS_OFF: &str = "Git signs are off (git_signs.enabled = false)";
/// Told in a diff or a review, which have changes of their own.
const NOT_HERE: &str = "Not in a diff or a review: open the file itself";

/// Whether `id` is one of the commands of [`KEYS`].
#[must_use]
pub(crate) fn is_command(id: &str) -> bool {
    KEYS.iter().any(|key| key.action == id)
}

/// Brings the signs up to date and shows what a command did. Returns `true`
/// when the screen needs a redraw.
pub(crate) fn sync(
    config: &RuviConfig,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    services: &mut RuntimeServices,
) -> bool {
    let signs = &config.git_signs;
    let worker = &mut services.git_signs;
    let redraw = worker.sync(editor, signs.enabled, signs.blame_line);
    let message = worker.take_message();
    let told = message.is_some();
    if told {
        modal.set_status_message(message);
    }
    let tree = services.plugins.get_mut::<FileTree>();
    let marked = tree.is_some_and(|tree| mark_tree(signs, tree, worker));
    redraw || told || marked
}

/// Gives the open file tree the Git state of its folder. Returns `true` when
/// its marks changed.
fn mark_tree(signs: &GitSignsConfig, tree: &mut FileTree, worker: &mut GitSignsWorker) -> bool {
    let wanted = signs.enabled && signs.file_tree && tree.is_open();
    let status = if wanted {
        worker.tree_status(tree.root(), tree.listing())
    } else if signs.enabled && signs.file_tree {
        return false;
    } else {
        std::sync::Arc::default()
    };
    tree.set_git_status(status)
}

/// The rows `selection` covers, or the change on the cursor's row.
fn pick(editor: &EditorState, selection: Option<&VisualSelectionSnapshot>) -> GitPick {
    let Some(selection) = selection else {
        return GitPick::Hunk(editor.cursor_row_byte_col().0.0);
    };
    let rope = editor.active_buffer().rope();
    let row_of = |at: ruvi_core::coords::CharIdx| rope.char_to_line(at.0.min(rope.len_chars()));
    let (anchor, cursor) = (row_of(selection.anchor), row_of(selection.cursor));
    GitPick::Rows(anchor.min(cursor), anchor.max(cursor))
}

/// Runs command `id` and shows what it did. Staging tells later, from its
/// thread.
pub(crate) fn run_command(
    id: &str,
    enabled: bool,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    worker: &mut GitSignsWorker,
) {
    // A preview would show a change that is no longer there.
    editor.close_cursor_float(FloatMode::Normal);
    let selection = modal.visual_selection_snapshot(editor);
    let pick = pick(editor, selection.as_ref());
    if selection.is_some() {
        let _ = modal.execute_action(Action::ExitVisual, editor);
    }
    let diff = matches!(id, DIFF_INDEX | DIFF_HEAD);
    let message = if !enabled {
        Some(SIGNS_OFF.to_owned())
    } else if diff && editor.close_git_diff() {
        // The same keys close what they opened.
        None
    } else if editor.in_diff_or_review() {
        Some(NOT_HERE.to_owned())
    } else {
        match id {
            STAGE_HUNK => worker.stage(editor, pick),
            STAGE_BUFFER => worker.stage(editor, GitPick::All),
            UNDO_STAGE => worker.undo_stage(editor),
            RESET_HUNK => Some(editor.reset_git_changes(pick)),
            RESET_BUFFER => Some(editor.reset_git_changes(GitPick::All)),
            BLAME_LINE => worker.blame_line(editor),
            TOGGLE_LINE_BLAME => Some(worker.toggle_line_blame()),
            DIFF_INDEX => worker.diff(editor, DiffBase::Index),
            DIFF_HEAD => worker.diff(editor, DiffBase::Head),
            _ => editor.preview_git_change(),
        }
    };
    if message.is_some() {
        modal.set_status_message(message);
    }
}

#[cfg(test)]
#[path = "git_changes_tests.rs"]
mod tests;
