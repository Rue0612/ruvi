//! The question about breakpoints that came back from disk and run code: they
//! are off until the user says yes (`[history.breakpoints]`).

use ruvi_core::breakpoints::Breakpoint;
use ruvi_core::editor::{EditorState, PlacedBreakpoint};
use ruvi_core::overlays::{DialogChoice, DialogSnapshot};
use ruvi_core::visible_text::visible_text;

use super::panel::place;
use super::screen::DebugScreen;
use crate::RuntimeServices;
use crate::app::dialog::{DialogOwner, DialogResolution};

const TITLE: &str = "Saved breakpoints";
const QUESTION: &str = "You wrote these before closing Ruvi. They run as code.";
const NOTE: &str = "Kept in Ruvi's own folder, which plugins can't change.";
const TURN_ON: usize = 0;
const LEAVE_OFF: usize = 1;
const DELETE: usize = 2;

/// One breakpoint in the question, with all the text that would run.
fn line(placed: &PlacedBreakpoint<'_>) -> String {
    let Breakpoint {
        condition, message, ..
    } = placed.breakpoint;
    let sign = placed.breakpoint.kind().sign();
    let mut line = format!("{sign} {}", place(placed.path, placed.row));
    for (word, text) in [("stop if", condition), ("print", message)] {
        if let Some(text) = text {
            for part in ["   ", word, " ", &visible_text(text)] {
                line.push_str(part);
            }
        }
    }
    line
}

fn dialog(editor: &EditorState) -> DialogSnapshot {
    let placed = editor.breakpoints();
    let waiting = placed.iter().filter(|p| p.breakpoint.waiting);
    let mut body = vec![QUESTION.to_owned()];
    body.extend(waiting.map(line));
    body.push(NOTE.to_owned());
    let choices = vec![
        DialogChoice::new("Turn them on", Some('1')),
        DialogChoice::new("Leave them off", Some('2')),
        DialogChoice::new("Delete them", Some('3')),
    ];
    DialogSnapshot::new(TITLE, body, choices, LEAVE_OFF)
}

/// Opens the question when a start waits for it.
pub(super) fn ask(editor: &mut EditorState, services: &mut RuntimeServices) -> bool {
    let screen = services.plugins.get_mut::<DebugScreen>();
    if screen.is_none_or(|screen| screen.after_saved.is_none())
        || services.dialog.is_open()
        || editor.dialog().is_some()
    {
        return false;
    }
    let dialog = dialog(editor);
    let owner = DialogOwner::Debugger;
    services.dialog.open_host_question(editor, owner, dialog)
}

/// Does what the user chose. Cancelling leaves them off.
pub(super) fn answer(resolution: DialogResolution, editor: &mut EditorState) {
    match resolution {
        DialogResolution::Chosen(TURN_ON) => editor.settle_waiting_breakpoints(true),
        DialogResolution::Chosen(DELETE) => editor.settle_waiting_breakpoints(false),
        _ => {}
    }
}

#[cfg(test)]
#[path = "saved_tests.rs"]
mod tests;
