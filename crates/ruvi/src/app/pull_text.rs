//! The title and the description of a pull request as a text of its own,
//! which the user edits with the usual keys before the question about it
//! comes back (decision 0164).

use ruvi_tui::ui::{Block, BlockRow, CellModifiers, KeyHint, draw_block};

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

/// The text that is open, and the review it is about.
#[derive(Debug)]
pub(crate) struct Editing {
    buffer: BufferId,
    review: ReviewAt,
    /// The description it was made of.
    planned: String,
}

/// Opens the text of the pull request of `review` in a tab.
pub(super) fn open(review: ReviewAt, editor: &mut EditorState, services: &mut RuntimeServices) {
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
    services.pull_text = Some(Editing {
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
    let open = services.pull_text.as_ref();
    if open.is_none_or(|open| open.buffer != here) {
        return;
    }
    let content = draw_block(grid, dock_area(editor), &HELP, theme);
    if content.height > 0 {
        let span = [(LINES.to_owned(), theme.float_fg, CellModifiers::NONE)];
        let at = (content.row, content.col);
        BlockRow::plain(theme.block_bg()).put(grid, at, &span, content.width.into());
    }
}

/// Asks about the pull request again once the user wrote its text or closed
/// it. Returns whether the screen changed.
pub(crate) fn tick(
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    services: &mut RuntimeServices,
) -> bool {
    let Some(buffer) = services.pull_text.as_ref().map(|open| open.buffer) else {
        return false;
    };
    let is_written = editor.take_returned() == Some(buffer);
    if !is_written && editor.is_shown(buffer) {
        return false;
    }
    let Some(Editing {
        review, planned, ..
    }) = services.pull_text.take()
    else {
        return false;
    };
    let text = editor.buffer(buffer).filter(|_| is_written);
    let text = text.map(|buf| buf.rope().to_string());
    editor.close_file(buffer);
    let Some(externals) = services.externals.as_mut() else {
        return true;
    };
    modal.set_status_message(None);
    let ui = externals.plugin_ui_mut();
    let written = text.as_deref().map(|text| (text, planned));
    match ui.text_edited(review, written, editor) {
        ReviewCommand::Done(message) => modal.set_status_message(message),
        finish => super::review::ask_finish(finish, editor, modal, services),
    }
    true
}
