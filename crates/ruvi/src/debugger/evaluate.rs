//! Running an expression in the stopped program: the field where the user
//! types it, and the question before it runs (decision 0059).

use ruvi_core::layout::Rect;
use ruvi_core::overlays::{DialogChoice, DialogSnapshot};
use ruvi_core::text_input::TextInput;
use ruvi_core::visible_text::visible_text;
use ruvi_protocols::dap::ExpressionQuestion;
use ruvi_tui::ui::docked_input::{DockedInputView, render_field};
use ruvi_tui::ui::{Block, CellGrid, CursorShape, UiTheme, draw_block, render_compact_fallback};

use super::panel::{place, short_name};
use super::stopped::Stopped;

const FIELD_TITLE: &str = "Evaluate an expression";
const PLACEHOLDER: &str = "total + 1";
const FIELD_COLS: usize = 68;
const FIELD_BLOCK: Block<'static> = Block {
    role: None,
    title: FIELD_TITLE,
    beside: "",
    keys: &[("Enter", "show the question"), ("Esc", "cancel")],
    airy: true,
};

const TITLE: &str = "Run this expression?";
/// The answer that runs it.
pub(super) const RUN: usize = 0;
const CANCEL: usize = 1;

/// Draws the field.
pub(super) fn draw(field: &TextInput, grid: &mut CellGrid, theme: &UiTheme) {
    let (width, height) = FIELD_BLOCK.size(FIELD_COLS, 1);
    let (Some(cols), Some(rows)) = (
        grid.width().checked_sub(width),
        grid.height().checked_sub(height),
    ) else {
        return render_compact_fallback(grid, FIELD_TITLE, field.text(), theme);
    };
    let area = Rect {
        row: rows / 2,
        col: cols / 2,
        width,
        height,
    };
    grid.dim(theme);
    let inner = draw_block(grid, area, &FIELD_BLOCK, theme);
    let view = DockedInputView {
        subject: None,
        prompt: "",
        placeholder: PLACEHOLDER,
        input: field,
        focused: true,
        notes: &[],
        warnings: &[],
    };
    let cursor = render_field(&view, inner, grid, theme);
    grid.set_cursor(cursor, CursorShape::Bar);
}

/// The question. It shows the whole expression, with the code of a character
/// that can't be seen, and starts on the answer that doesn't run it.
pub(super) fn dialog(question: &ExpressionQuestion, stopped: &Stopped) -> DialogSnapshot {
    let frame = stopped.frame();
    let name = frame.map_or("", |frame| short_name(&frame.name));
    let at = frame
        .and_then(Stopped::place)
        .map(|(path, row)| format!(", {}", place(path, row)))
        .unwrap_or_default();
    let warning = format!(
        "In {name}{at}. It can call the program's functions and run any code as you. \
         Yes is only for this one time."
    );
    DialogSnapshot::new(
        TITLE,
        vec![visible_text(question.text()).into_owned(), warning],
        vec![
            DialogChoice::new("Run it", Some('y')),
            DialogChoice::new("Cancel", Some('n')),
        ],
        CANCEL,
    )
    .select(CANCEL)
}

/// Opens the question of a submitted expression.
pub(super) fn ask(
    editor: &mut ruvi_core::editor::EditorState,
    services: &mut crate::RuntimeServices,
) -> bool {
    if services.dialog.is_open() || editor.dialog().is_some() {
        return false;
    }
    let screen = services.plugins.get_mut::<super::screen::DebugScreen>();
    let Some(run) = screen.map(|screen| &mut screen.run) else {
        return false;
    };
    let (Some(question), Some(stopped)) = (&run.question, &run.stopped) else {
        run.question = None;
        return false;
    };
    let dialog = dialog(question, stopped);
    services
        .dialog
        .open_host_question(editor, crate::app::dialog::DialogOwner::Debugger, dialog)
}
