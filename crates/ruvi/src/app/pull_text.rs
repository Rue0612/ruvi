//! The title and the description of a pull request as a text of its own,
//! which the user edits with the usual keys before the question about it
//! comes back (decision 0164).

use ruvi_tui::ui::{Block, BlockRow, CellModifiers, KeyHint, draw_block};

use crate::external_plugins::review_text::Planned;
use crate::external_plugins::{ReviewAt, ReviewCommand, dock_area};
use crate::*;

/// What the text is called, where a file has its name.
const NAME: &str = "Pull request text";
/// What its lines are. It stays under the text.
const LINES: &str = "The first line is the title. The rest is the description.";
/// How to go back to the question.
const KEYS: [KeyHint<'static>; 2] = [
    (":w", "back to the question with your text"),
    (":q!", "back without it"),
];
/// The box under the text that says both.
const HELP: Block<'static> = Block {
    role: None,
    title: "Edit the pull request",
    beside: "",
    keys: &KEYS,
    airy: false,
};

/// A text that is open, and the review it is about.
#[derive(Debug)]
pub(crate) struct Editing {
    buffer: BufferId,
    review: ReviewAt,
    /// What it was made for.
    planned: Planned,
}

/// Opens the text of the pull request of `review` in a tab, or goes to it when
/// it is open.
pub(super) fn open(review: ReviewAt, editor: &mut EditorState, services: &mut RuntimeServices) {
    let mut texts = services.pull_texts.iter();
    if let Some(open) = texts.find(|open| open.review.id() == review.id()) {
        editor.go_to_tab_of(open.buffer);
        return;
    }
    let Some(externals) = services.externals.as_mut() else {
        return;
    };
    let Some((text, planned)) = externals.plugin_ui_mut().text_to_edit(review) else {
        return;
    };
    let buffer = editor.add_unsaved(&text);
    editor.set_returned_draft(buffer);
    editor.set_unsaved_name(buffer, Some(NAME.to_owned()));
    editor.tab_split_active();
    editor.switch_buffer(buffer);
    editor.set_cursor(CharIdx(0));
    let (_, rows) = HELP.size(LINES.len(), 1);
    editor.set_tab_dock_rows(editor.active_tab_id(), rows);
    if let Some(buf) = editor.buffer_mut(buffer) {
        buf.set_filetype(Some("markdown".to_owned()));
    }
    services.pull_texts.push(Editing {
        buffer,
        review,
        planned,
    });
}

/// Draws how to go on under the text, when it is on the screen.
pub(super) fn render(
    services: &RuntimeServices,
    editor: &EditorState,
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    let here = editor.active_buffer_id();
    if !services.pull_texts.iter().any(|open| open.buffer == here) {
        return;
    }
    let content = draw_block(grid, dock_area(editor), &HELP, theme);
    if content.height > 0 {
        let span = [(LINES.to_owned(), theme.float_fg, CellModifiers::NONE)];
        let at = (content.row, content.col);
        BlockRow::plain(theme.block_bg()).put(grid, at, &span, content.width.into());
    }
}

/// Asks about a pull request again once the user wrote its text or closed it. Returns whether the screen changed.
pub(crate) fn tick(
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    services: &mut RuntimeServices,
) -> bool {
    let mut changed = false;
    while let Some((open, is_written)) = ended(editor, &mut services.pull_texts) {
        go_back(open, is_written, editor, modal, services);
        changed = true;
    }
    changed
}

/// Takes one of `texts` that the user wrote or closed, and whether they wrote
/// it.
fn ended(editor: &mut EditorState, texts: &mut Vec<Editing>) -> Option<(Editing, bool)> {
    while let Some(written) = editor.take_returned() {
        if let Some(at) = texts.iter().position(|open| open.buffer == written) {
            return Some((texts.remove(at), true));
        }
    }
    let closed = texts
        .iter()
        .position(|open| !editor.is_shown(open.buffer))?;
    Some((texts.remove(closed), false))
}

/// Closes the text and asks about its pull request again.
fn go_back(
    open: Editing,
    is_written: bool,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    services: &mut RuntimeServices,
) {
    let Editing {
        buffer,
        review,
        planned,
    } = open;
    let text = editor.buffer(buffer).filter(|_| is_written);
    let text = text.map(|buf| buf.rope().to_string());
    editor.close_file(buffer);
    let Some(externals) = services.externals.as_mut() else {
        return;
    };
    modal.set_status_message(None);
    let ui = externals.plugin_ui_mut();
    let written = text.as_deref().map(|text| (text, planned));
    match ui.text_edited(review, written, editor) {
        ReviewCommand::Done(message) => modal.set_status_message(message),
        finish => super::review::ask_finish(finish, editor, modal, services),
    }
}

#[cfg(test)]
#[path = "pull_text_tests.rs"]
mod tests;
