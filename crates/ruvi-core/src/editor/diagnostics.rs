//! Diagnostics from language servers, and the float at the cursor that shows
//! them (also used for hover text).

use super::*;

/// The mode a cursor float belongs to; it closes when that mode ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FloatMode {
    /// Hover, diagnostics and the code action menu.
    Normal,
    /// Signature help, opened while typing.
    Insert,
}

/// The cursor float and what it was opened for; it closes when any of that changes.
#[derive(Clone, Debug)]
pub(super) struct CursorFloatState {
    buffer: BufferId,
    cursor: CharIdx,
    version: BufferVersion,
    mode: FloatMode,
    pub(super) float: CursorFloatSnapshot,
}

/// A diagnostic resolved to 0-based `(line, char_col)` coordinates in its buffer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocatedDiagnostic {
    /// Buffer that owns this diagnostic.
    pub buffer: BufferId,
    /// File path of the buffer, if bound to a file.
    pub path: Option<PathBuf>,
    /// 0-based start line.
    pub line: usize,
    /// 0-based start character column (Unicode scalar values).
    pub col: usize,
    /// 0-based end line.
    pub end_line: usize,
    /// 0-based end character column (Unicode scalar values).
    pub end_col: usize,
    /// Severity.
    pub severity: crate::diagnostics::DiagnosticSeverity,
    /// Diagnostic message.
    pub message: String,
    /// Reporting tool (`rustc`, `clippy`), if given.
    pub source: Option<String>,
    /// Diagnostic code (`E0308`), if given.
    pub code: Option<String>,
    /// Name of the server that published it.
    pub server: String,
}

/// Converts a byte offset in `rope` to 0-based `(line, char_col)` coordinates,
/// clamping safely to `rope.len_bytes()` and mid-codepoint offsets.
fn byte_to_line_char_col(rope: &ropey::Rope, byte: usize) -> (usize, usize) {
    let clamped = byte.min(rope.len_bytes());
    let char_idx = rope.byte_to_char(clamped);
    let line = rope.char_to_line(char_idx);
    let col = char_idx - rope.line_to_char(line);
    (line, col)
}

impl EditorState {
    /// Records what `server` published for `id`; `base` is the buffer version
    /// the ranges of `items` are valid for (see [`crate::diagnostics`]).
    /// Returns `false` when the buffer is gone or its history no longer
    /// reaches `base`.
    pub fn publish_diagnostics(
        &mut self,
        id: BufferId,
        server: &str,
        base: BufferVersion,
        items: Vec<crate::diagnostics::Diagnostic>,
    ) -> bool {
        let Some(buf) = self.buffers.get(&id) else {
            return false;
        };
        self.diagnostics.publish(id, server, base, items, buf)
    }

    /// Forgets what plugins that are not in `running` marked. Returns whether
    /// anything went.
    pub fn retain_plugin_diagnostics(&mut self, running: &BTreeSet<String>) -> bool {
        self.diagnostics.retain_plugins(running)
    }

    /// Carries every stored diagnostic to its buffer's current version and
    /// forgets those of closed buffers. Cheap when nothing changed.
    pub fn rebase_diagnostics(&mut self) {
        if self.diagnostics.is_empty() {
            return;
        }
        let alive: BTreeSet<BufferId> = self.buffers.keys().copied().collect();
        self.diagnostics.retain_buffers(&alive);
        for (id, buf) in &self.buffers {
            self.diagnostics.rebase_buffer(*id, buf);
        }
    }

    /// The active buffer's diagnostics at its current text.
    #[must_use]
    pub fn active_diagnostics(&self) -> Vec<crate::diagnostics::Diagnostic> {
        self.diagnostics
            .for_buffer(self.active_buffer_id(), self.active_buffer())
    }

    /// Diagnostics for buffer `id` at its current text, resolved to 0-based
    /// `(line, char_col)` coordinates. Returns `None` when `id` is not open.
    #[must_use]
    pub fn buffer_diagnostics(&self, id: BufferId) -> Option<Vec<LocatedDiagnostic>> {
        let buf = self.buffers.get(&id)?;
        Some(self.located_diagnostics_for(id, buf))
    }

    /// Diagnostics across all open buffers (in [`BufferId`] order), resolved to
    /// 0-based `(line, char_col)` coordinates.
    #[must_use]
    pub fn all_diagnostics(&self) -> Vec<LocatedDiagnostic> {
        let mut out = Vec::new();
        for (&id, buf) in &self.buffers {
            out.extend(self.located_diagnostics_for(id, buf));
        }
        out
    }

    fn located_diagnostics_for(&self, id: BufferId, buf: &Buffer) -> Vec<LocatedDiagnostic> {
        let items = self.diagnostics.for_buffer(id, buf);
        if items.is_empty() {
            return Vec::new();
        }
        let rope = buf.rope();
        let path = buf.path().cloned();
        items
            .into_iter()
            .map(|d| {
                let (line, col) = byte_to_line_char_col(rope, d.range.start);
                let (end_line, end_col) = byte_to_line_char_col(rope, d.range.end);
                LocatedDiagnostic {
                    buffer: id,
                    path: path.clone(),
                    line,
                    col,
                    end_line,
                    end_col,
                    severity: d.severity,
                    message: d.message,
                    source: d.source,
                    code: d.code,
                    server: d.server,
                }
            })
            .collect()
    }

    /// `]d` / `[d`: moves the cursor `count` diagnostics forward or back
    /// (wrapping) and returns the message to show, or `None` when the
    /// buffer has no diagnostics.
    pub fn jump_diagnostic(&mut self, forward: bool, count: usize) -> Option<String> {
        let all = self.active_diagnostics();
        let rope = self.active_buffer().rope();
        let cursor = rope.char_to_byte(self.cursor().0.min(rope.len_chars()));
        let target = crate::diagnostics::jump_target(&all, cursor, forward, count)?;
        let message = crate::diagnostics::jump_message(&all, target);
        let char_idx = CharIdx(rope.byte_to_char(target.range.start.min(rope.len_bytes())));
        self.set_cursor(char_idx);
        self.open_diagnostic_float(false);
        Some(message)
    }

    /// Opens the diagnostics float at the cursor, like `vim.diagnostic.open_float`:
    /// `line == false` shows what covers the cursor (after `]d`), `line == true`
    /// everything on the cursor's line (`<C-w>d`). Returns `false` when there is
    /// nothing to show. The float closes when the cursor or the text changes.
    pub fn open_diagnostic_float(&mut self, line: bool) -> bool {
        let all = self.active_diagnostics();
        let buf = self.active_buffer();
        let cursor = buf
            .rope()
            .char_to_byte(self.cursor().0.min(buf.rope().len_chars()));
        let shown = crate::diagnostics::at_cursor(&all, buf, cursor, line);
        if shown.is_empty() {
            self.cursor_float = None;
            return false;
        }
        let lines = crate::diagnostics::float_lines(&shown);
        self.open_float(String::new(), lines, None, FloatMode::Normal);
        true
    }

    /// Opens a plain text float at the cursor, such as the LSP hover on `K`. It
    /// closes when the cursor or the text changes or `mode` ends.
    pub fn open_text_float(&mut self, lines: Vec<String>, mode: FloatMode) {
        let lines = lines.into_iter().map(|l| (FloatInk::Plain, l)).collect();
        self.open_float(String::new(), lines, None, mode);
    }

    /// Opens a menu at the cursor, such as the code actions, with the row
    /// `selected` marked. It closes as [`Self::open_text_float`] does.
    pub fn open_menu_float(&mut self, title: &str, lines: Vec<String>, selected: usize) {
        let lines = lines.into_iter().map(|l| (FloatInk::Plain, l)).collect();
        self.open_float(title.to_owned(), lines, Some(selected), FloatMode::Normal);
    }

    /// Opens a float at the cursor, as [`Self::open_text_float`] does.
    pub(super) fn open_float(
        &mut self,
        title: String,
        lines: Vec<(FloatInk, String)>,
        selected: Option<usize>,
        mode: FloatMode,
    ) {
        let buf = self.active_buffer();
        self.cursor_float = Some(CursorFloatState {
            buffer: self.active_buffer_id(),
            cursor: self.cursor(),
            version: buf.version(),
            mode,
            float: CursorFloatSnapshot {
                title,
                lines,
                selected,
                scroll_offset: 0,
                spans: Vec::new(),
            },
        });
    }

    /// Returns the active non-selectable cursor float for `mode`, if it is the
    /// one on screen (the completion menu covers it).
    #[must_use]
    pub fn cursor_float_for(&self, mode: FloatMode) -> Option<&CursorFloatSnapshot> {
        if self.completion_menu.is_some() {
            return None;
        }
        self.cursor_float
            .as_ref()
            .filter(|f| f.mode == mode && f.float.selected.is_none())
            .map(|f| &f.float)
    }

    /// Scrolls the active non-selectable cursor float by `delta` wrapped rows,
    /// clamping both the starting offset and the result to `0..=max_offset`.
    /// Returns `false` when no non-selectable cursor float is shown.
    pub fn scroll_cursor_float(&mut self, delta: isize, max_offset: usize) -> bool {
        if self.completion_menu.is_some() {
            return false;
        }
        let Some(state) = self.cursor_float.as_mut() else {
            return false;
        };
        if state.float.selected.is_some() {
            return false;
        }
        let current = state.float.scroll_offset.min(max_offset);
        state.float.scroll_offset = if delta >= 0 {
            current.saturating_add(delta.unsigned_abs()).min(max_offset)
        } else {
            current.saturating_sub(delta.unsigned_abs())
        };
        true
    }

    /// Closes the cursor float of `mode` if it is the one on screen (the
    /// completion menu covers it). Returns whether it closed.
    pub fn close_cursor_float(&mut self, mode: FloatMode) -> bool {
        let shown = self.completion_menu.is_none()
            && self.cursor_float.as_ref().is_some_and(|f| f.mode == mode);
        if shown {
            self.cursor_float = None;
        }
        shown
    }

    /// Shows (`Some`) or hides (`None`) the completion menu under the cursor.
    pub fn set_completion_menu(&mut self, menu: Option<CursorFloatSnapshot>) {
        self.completion_menu = menu;
    }

    /// Closes the cursor float when the cursor, buffer or text moved since it
    /// opened, or when `mode` is not the one it belongs to.
    pub fn prune_cursor_float(&mut self, mode: Option<FloatMode>) {
        let stale = match &self.cursor_float {
            None => return,
            Some(f) => {
                mode != Some(f.mode)
                    || f.buffer != self.active_buffer_id()
                    || f.cursor != self.cursor()
                    || f.version != self.active_buffer().version()
            }
        };
        if stale {
            self.cursor_float = None;
        }
    }

    /// `<leader>q`: fills the active window's location list with the buffer's
    /// diagnostics (`vim.diagnostic.setloclist`) and opens it. Returns the
    /// number of entries.
    pub fn diagnostics_to_loclist(&mut self) -> usize {
        use crate::diagnostics::DiagnosticSeverity as Sev;
        use crate::quickfix::DiagSeverity;
        let all = self.active_diagnostics();
        let buf = self.active_buffer();
        let rope = buf.rope();
        let path = buf.path().cloned().unwrap_or_default();
        let buffer_id = self.active_buffer_id();
        let entries: Vec<QuickfixEntry> = all
            .iter()
            .map(|d| {
                let start = d.range.start.min(rope.len_bytes());
                let row = rope.byte_to_line(start);
                QuickfixEntry {
                    path: path.clone(),
                    buffer_id: Some(buffer_id),
                    row: BufferRow(row),
                    col: start - rope.line_to_byte(row),
                    text: d.message.lines().next().unwrap_or("").trim().to_owned(),
                    severity: match d.severity {
                        Sev::Error => DiagSeverity::Error,
                        Sev::Warn => DiagSeverity::Warning,
                        Sev::Info => DiagSeverity::Info,
                        Sev::Hint => DiagSeverity::Hint,
                    },
                    code: d.code.clone(),
                }
            })
            .collect();
        let count = entries.len();
        let list = self.active_loclist_mut();
        list.set_entries(entries);
        list.set_title(Some(crate::list_panel::PROBLEMS_TITLE.to_owned()));
        self.open_quickfix_window(QfWindowKind::Location(self.active_window));
        count
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scroll_cursor_float_clamps_and_survives_prune() {
        let mut editor = EditorState::new();
        editor.open_text("hello world\n", None);
        let lines: Vec<String> = (0..12).map(|i| format!("line {i}")).collect();
        editor.open_text_float(lines, FloatMode::Normal);

        assert_eq!(
            editor
                .cursor_float_for(FloatMode::Normal)
                .unwrap()
                .scroll_offset,
            0
        );
        assert!(editor.cursor_float_for(FloatMode::Insert).is_none());

        assert!(editor.scroll_cursor_float(4, 6));
        assert_eq!(
            editor
                .cursor_float_for(FloatMode::Normal)
                .unwrap()
                .scroll_offset,
            4
        );

        // Scrolling past bottom clamps to max_offset.
        assert!(editor.scroll_cursor_float(10, 6));
        assert_eq!(
            editor
                .cursor_float_for(FloatMode::Normal)
                .unwrap()
                .scroll_offset,
            6
        );

        // Shrinking max_offset (e.g. wider terminal on resize) clamps before applying delta.
        assert!(editor.scroll_cursor_float(-1, 3));
        assert_eq!(
            editor
                .cursor_float_for(FloatMode::Normal)
                .unwrap()
                .scroll_offset,
            2
        );

        // Scrolling past top clamps to 0.
        assert!(editor.scroll_cursor_float(-10, 3));
        assert_eq!(
            editor
                .cursor_float_for(FloatMode::Normal)
                .unwrap()
                .scroll_offset,
            0
        );

        // Cursor, buffer, version, and mode did not change, so prune keeps the float open.
        editor.prune_cursor_float(Some(FloatMode::Normal));
        assert!(editor.cursor_float_for(FloatMode::Normal).is_some());

        // Completion menu covers cursor_float.
        editor.set_completion_menu(Some(CursorFloatSnapshot {
            title: "Completion".into(),
            lines: vec![(FloatInk::Plain, "item".into())],
            selected: Some(0),
            scroll_offset: 0,
            spans: Vec::new(),
        }));
        assert!(editor.cursor_float_for(FloatMode::Normal).is_none());
        assert!(!editor.scroll_cursor_float(1, 5));
        editor.set_completion_menu(None);

        assert!(editor.close_cursor_float(FloatMode::Normal));
        assert!(editor.cursor_float_for(FloatMode::Normal).is_none());
        assert!(!editor.scroll_cursor_float(1, 5));
    }
}
