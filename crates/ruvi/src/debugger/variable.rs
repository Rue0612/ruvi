//! What the screen does with the variable at the cursor or under the mouse:
//! it shows its value and watches it.

use std::time::{Duration, Instant};

use ruvi_core::editor::EditorState;

use super::screen::DebugScreen;
use super::stopped::VariablePath;
use super::value::{Did, ValueWindow, variable_under};
use super::watch::{named_at, written};

const NOT_STOPPED_YET: &str = "Stop the program first, to watch a variable of it";
pub(super) const NO_VARIABLE: &str = "No variable of this call at the cursor";

impl DebugScreen {
    /// The variable of the current call that the code names at the cursor.
    /// Says why when there is none.
    pub(super) fn variable_at_cursor(&mut self, editor: &EditorState) -> Option<VariablePath> {
        let Some(stopped) = &self.run.stopped else {
            self.run.say(NOT_STOPPED_YET);
            return None;
        };
        let (row, byte) = editor.cursor_row_byte_col();
        let line = editor.active_buffer().rope().line(row.0).to_string();
        let named = named_at(&line, byte).filter(|path| stopped.has_local(&path[1]));
        if named.is_none() {
            self.run.say(NO_VARIABLE);
        }
        named
    }

    pub(super) fn value_at_cursor(&mut self, editor: &EditorState) {
        let path = self.variable_at_cursor(editor);
        self.value = path.map(|path| ValueWindow::new(path, None, editor));
    }

    pub(super) fn close_value(&mut self) {
        self.value_changed |= self.value.take().is_some();
        self.hover.clear();
    }

    /// The mouse moved to `(row, col)`.
    pub(super) fn hover(&mut self, at: (u16, u16), editor: &EditorState, term: (u16, u16)) {
        let Some(stopped) = &self.run.stopped else {
            return;
        };
        let over = |value: &ValueWindow| value.keys || value.covers(at, term);
        if self.value.as_ref().is_some_and(over) {
            return self.hover.clear();
        }
        let path = variable_under(at, editor, term);
        let path = path.filter(|path| stopped.has_local(&path[1]));
        let left = self
            .hover
            .moved(path, at, self.value.as_ref(), Instant::now());
        if left {
            self.value = None;
            self.value_changed = true;
        }
    }

    pub(super) fn hover_wait(&self, now: Instant) -> Option<Duration> {
        self.hover.wait(now)
    }

    /// Brings the window with a value up to date. `cursor` is the cursor's
    /// cell. Returns whether the window has to be drawn again.
    pub(super) fn show_value(
        &mut self,
        editor: &EditorState,
        cursor: Option<(u16, u16)>,
        now: Instant,
    ) -> bool {
        let mut changed = std::mem::take(&mut self.value_changed);
        if let Some((path, at)) = self.hover.take(now) {
            self.value = Some(ValueWindow::new(path, Some(at), editor));
        }
        let Some(value) = &mut self.value else {
            return changed;
        };
        value.at = value.at.or(cursor);
        let stopped = self.run.stopped.as_ref();
        let read = stopped.and_then(|stopped| value.refresh(stopped, &self.run.panel, editor));
        if let Some((wanted, new)) = read {
            changed |= new;
            self.run.read_parts(wanted);
        } else {
            self.value = None;
            changed = true;
        }
        changed
    }

    /// Does what a key or a click asked of the window with a value.
    pub(super) fn value_did(&mut self, did: Did) {
        self.value_changed = true;
        match did {
            Did::Nothing => {}
            Did::Close | Did::Other => self.close_value(),
            Did::Toggle(key) => self.run.panel.toggle(key),
            Did::Watch(path) => {
                self.toggle_watch(&path);
                self.close_value();
            }
        }
    }

    /// Watches the variable at the cursor, or no longer.
    pub(super) fn watch_at_cursor(&mut self, editor: &EditorState) {
        if let Some(path) = self.variable_at_cursor(editor) {
            self.toggle_watch(&path);
        }
    }

    pub(super) fn toggle_watch(&mut self, path: &VariablePath) {
        let name = written(path);
        self.run.panel.toggle_watch(path.clone());
        self.run.say(if self.run.panel.is_watched(path) {
            format!("Watching {name}")
        } else {
            format!("No longer watching {name}")
        });
    }
}
