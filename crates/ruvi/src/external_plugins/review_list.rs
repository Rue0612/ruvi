//! A review that shows a list of texts, such as notes, and not a change
//! (decision 0118): plain text the user edits, with the heading of each text
//! drawn as a rule that says whether it is kept, and the keys that answer
//! under it.
//!
//! The headings are the lines the file has already and each hunk is the text
//! under one. A heading that the user changed or deleted is a change like any
//! other: it joins the hunk under it, which then waits for an answer again.

use std::collections::BTreeMap;
use std::path::Path;

use ruvi_core::coords::BufferRow;
use ruvi_core::editor::{BufferId, EditorState, ListRow, WindowVirtualLines};
use ruvi_core::review::{HunkDecision, ReviewFile, ReviewSession};
use ruvi_modal::{KeyScope, KeymapRegistry, Mode};
use ruvi_protocols::jsonrpc::ResponseError;
use ruvi_protocols::plugin::{
    MAX_LIST_NAME, ReviewAppliedFile, ReviewFileChange, ReviewProposeParams,
};
use ruvi_tui::ui::{CellGrid, KeyHint, UiTheme, gutter_width, put_keys_on, sanitize_text};

use super::host_ui::PluginUi;
use super::invalid;
use super::key_hints::keys_in;
use super::key_name::key_name;
use super::map_tab::bar_area;
use super::review::is_buffer_of;
use super::review_actions::{ACCEPT_HUNK, FINISH, KEYS, REJECT_FILE, REJECT_HUNK, Tally};

/// Rows under the list: a blank one, then the keys.
pub(super) const LIST_BAR_ROWS: u16 = 2;
/// Goes to the next text. It is Vim's own key for the next change.
const NEXT_KEY: &str = "]c";
/// Why a file can't be in a list. Follows its name.
pub(super) const OPEN_ELSEWHERE: &str = "is open as another file: a `list` can't change it";

/// The name of one text in `params`, when they are a list. Refuses a name
/// that can't be shown, the changes of [`check_changes`], and a plan for a pull
/// request.
pub(super) fn list_name(params: &ReviewProposeParams) -> Result<Option<String>, ResponseError> {
    let Some(name) = params.list.as_deref() else {
        return Ok(None);
    };
    let shown = sanitize_text(name);
    let shown = shown.trim();
    if shown.is_empty() || shown.chars().count() > MAX_LIST_NAME {
        return Err(invalid(format!(
            "`list` is what one text is called, in 1 to {MAX_LIST_NAME} characters"
        )));
    }
    check_changes(&params.changes)?;
    if params.pull_request.is_some() {
        return Err(invalid("a `list` can't become a pull request"));
    }
    Ok(Some(shown.to_owned()))
}

/// Refuses what a list can't do: delete a file, or name one by its buffer.
pub(super) fn check_changes(changes: &[ReviewFileChange]) -> Result<(), ResponseError> {
    if changes.iter().any(|change| change.delete) {
        return Err(invalid("a `list` can't delete files"));
    }
    if changes.iter().any(|change| change.buffer.is_some()) {
        return Err(invalid("a `list` names its files by `path`"));
    }
    Ok(())
}

/// Whether the file at `path`, one of a list, is also open as another file: by
/// another name of the same file on disk. The list would change that one too.
pub(super) fn is_open_elsewhere(path: &Path, editor: &EditorState) -> bool {
    editor
        .buffer_ids()
        .filter_map(|id| editor.buffer(id))
        .any(|buf| is_buffer_of(buf, path) && !buf.holds_file(path))
}

/// Refuses a list with a file that [`is_open_elsewhere`].
pub(super) fn check_files(files: &[ReviewFile], editor: &EditorState) -> Result<(), ResponseError> {
    let open = |file: &&ReviewFile| is_open_elsewhere(&file.path, editor);
    files.iter().find(open).map_or(Ok(()), |file| {
        let path = file.path.display();
        Err(invalid(format!("`{path}` {OPEN_ELSEWHERE}")))
    })
}

/// The rows of `file` that are a heading or the title of a text.
fn list_rows(file: &ReviewFile) -> BTreeMap<BufferRow, ListRow> {
    let texts = || file.hunks.iter().filter(|h| h.diff.new_count > 0);
    let in_a_text = |row: usize| {
        texts().any(|h| (h.diff.new_start..h.diff.new_start + h.diff.new_count).contains(&row))
    };
    let mut rows = BTreeMap::new();
    for (row, line) in file.after_lines.iter().enumerate() {
        if line.trim().is_empty() || in_a_text(row) {
            continue;
        }
        let under = texts().find(|h| h.diff.new_start == row + 1);
        rows.insert(BufferRow(row), ListRow::Heading(under.map(|h| h.decision)));
        if under.is_some() {
            rows.insert(BufferRow(row + 1), ListRow::Title);
        }
    }
    rows
}

/// How a window shows `file`, which holds a list of texts.
pub(super) fn list_lines(file: &ReviewFile) -> WindowVirtualLines {
    WindowVirtualLines {
        list_rows: list_rows(file),
        ..WindowVirtualLines::default()
    }
}

/// The text whose heading is at `row` of the proposal of `file`.
pub(super) fn hunk_of_heading(file: &ReviewFile, row: usize) -> Option<usize> {
    list_rows(file).get(&BufferRow(row))?;
    file.hunks
        .iter()
        .position(|h| h.diff.new_count > 0 && h.diff.new_start == row + 1)
}

/// Closes the buffers that a finished list was saved through, but for those
/// in `open`: its file is the plugin's own, which the user never opened.
pub(super) fn close_unseen(
    applied: &mut [ReviewAppliedFile],
    saved: &mut Vec<BufferId>,
    open: &[BufferId],
    editor: &mut EditorState,
) {
    for file in applied {
        let unseen = file.buffer.map(|buffer| BufferId(buffer.0));
        let Some(id) = unseen.filter(|id| !open.contains(id)) else {
            continue;
        };
        if editor.delete_buffer(id, true).is_ok() {
            saved.retain(|other| *other != id);
            (file.buffer, file.version) = (None, None);
        }
    }
}

/// The user's keys that answer a list, as a person reads them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ListKeys {
    keep: String,
    leave: String,
    finish: String,
}

impl ListKeys {
    fn read(registry: &KeymapRegistry) -> Self {
        let scope = KeyScope::Global(Mode::Normal);
        let key = |id| spaced(&keys_in(registry, &scope, KEYS, &[id]).concat());
        Self {
            keep: key(ACCEPT_HUNK),
            leave: key(REJECT_HUNK),
            finish: key(FINISH),
        }
    }

    /// The keys that do something now, and what.
    fn shown(&self, session: &ReviewSession, name: &str) -> Vec<(&str, String)> {
        let file = session.files.get(session.active_file);
        let hunk = file.and_then(|f| f.hunks.get(session.active_hunk));
        let tally = Tally::of(session);
        let mut keys = Vec::new();
        match hunk.map(|h| h.decision) {
            Some(HunkDecision::Accepted) => {
                keys.push((self.leave.as_str(), format!("leave this {name} out")));
            }
            Some(_) => keys.push((self.keep.as_str(), format!("keep this {name}"))),
            None => {}
        }
        let kept = match tally.accepted {
            0 => "none".to_owned(),
            count => count.to_string(),
        };
        keys.push((self.finish.as_str(), format!("finish, keeping {kept}")));
        if tally.accepted + tally.rejected + tally.pending > 1 {
            keys.push((NEXT_KEY, format!("next {name}")));
        }
        keys.retain(|(key, _)| !key.is_empty());
        keys
    }
}

/// `keys` as a person reads them, with a space between: `<Space>hah` is
/// `Space h a h`.
fn spaced(keys: &str) -> String {
    let mut out = Vec::new();
    let mut rest = keys;
    while let Some(first) = rest.chars().next() {
        let named = rest.starts_with('<').then(|| rest.find('>')).flatten();
        let (key, after) = rest.split_at(named.map_or(first.len_utf8(), |end| end + 1));
        out.push(key_name(key));
        rest = after;
    }
    out.join(" ")
}

impl PluginUi {
    /// Reads the keys shown under a list from the user's `[keymaps]`, when
    /// they changed.
    pub(crate) fn sync_list_keys(&mut self, registry: &KeymapRegistry) {
        let revision = registry.revision();
        let old = self.reviews.list_keys.as_ref().map(|(at, _)| *at);
        if old != Some(revision)
            && self
                .reviews
                .store
                .sessions()
                .iter()
                .any(|s| s.list.is_some())
        {
            self.reviews.list_keys = Some((revision, ListKeys::read(registry)));
        }
    }

    /// Leaves out the text under the cursor, or with `id` [`REJECT_FILE`]
    /// all of them. A list asks for no reason: nobody works on it again.
    /// Returns `None` when the review in the active tab isn't a list.
    pub(super) fn leave_out(&mut self, id: &str, editor: &EditorState) -> Option<LeftOut> {
        let (session, view) = self.reviews.here(editor)?;
        session.list.as_ref()?;
        let (review, file) = (session.id, view.shown());
        let under_cursor = view.hunk_under_cursor(editor, session);
        let file = self.reviews.store.get_mut(review)?.files.get_mut(file)?;
        let hunks = if id == REJECT_FILE {
            0..file.hunks.len()
        } else {
            let Some((_, hunk)) = under_cursor else {
                return Some(LeftOut::NoText);
            };
            hunk..hunk + 1
        };
        for hunk in hunks {
            // Kept empty, so that the plugin hears which text the user left
            // out, and not only that it isn't kept.
            file.decide(hunk, HunkDecision::Rejected, Some(String::new()));
        }
        Some(LeftOut::Done)
    }

    /// Draws the keys under the list of texts in the active tab. Returns
    /// whether there is one.
    pub(crate) fn render_list_bar(
        &self,
        editor: &EditorState,
        grid: &mut CellGrid,
        theme: &UiTheme,
    ) -> bool {
        let Some((session, _)) = self.reviews.here(editor) else {
            return false;
        };
        let Some(name) = &session.list else {
            return false;
        };
        let area = bar_area(editor);
        let Some(row) = (area.row + area.height).checked_sub(1) else {
            return true;
        };
        let Some((_, keys)) = &self.reviews.list_keys else {
            return true;
        };
        let keys = keys.shown(session, name);
        let hints: Vec<KeyHint> = keys.iter().map(|(k, does)| (*k, does.as_str())).collect();
        let window = editor.active_window();
        let lines = editor.active_buffer().len_lines();
        // Under the text, not under its numbers.
        let gutter = gutter_width(lines, &window.options).min(area.width);
        let room = usize::from(area.width - gutter);
        put_keys_on(
            grid,
            (row, area.col + gutter),
            &hints,
            room,
            theme.bg,
            theme,
        );
        true
    }
}

/// What came of leaving a text out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LeftOut {
    Done,
    /// The cursor is on no text.
    NoText,
}

#[cfg(test)]
#[path = "review_list_tests.rs"]
mod tests;
