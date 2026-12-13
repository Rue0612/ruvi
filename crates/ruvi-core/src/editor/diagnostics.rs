//! Diagnostics from language servers, and the float at the cursor that shows
//! them (also used for hover text).

use super::*;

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

    /// Forgets what `server` reported (it stopped).
    pub fn clear_server_diagnostics(&mut self, server: &str) {
        self.diagnostics.clear_server(server);
    }

    /// The active buffer's diagnostics at its current text.
    #[must_use]
    pub fn active_diagnostics(&self) -> Vec<crate::diagnostics::Diagnostic> {
        self.diagnostics
            .for_buffer(self.active_buffer_id(), self.active_buffer())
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
        self.cursor_float = Some(CursorFloatState {
            buffer: self.active_buffer_id(),
            cursor: self.cursor(),
            version: buf.version(),
            float: CursorFloatSnapshot {
                title: "Diagnostics".to_owned(),
                lines: crate::diagnostics::float_lines(&shown),
                plain: false,
            },
        });
        true
    }

    /// Opens a plain text float at the cursor (the LSP hover on `K`). It
    /// closes when the cursor or the text changes, like the diagnostics float.
    pub fn open_text_float(&mut self, title: &str, lines: Vec<String>) {
        let buf = self.active_buffer();
        self.cursor_float = Some(CursorFloatState {
            buffer: self.active_buffer_id(),
            cursor: self.cursor(),
            version: buf.version(),
            float: CursorFloatSnapshot {
                title: title.to_owned(),
                lines: lines
                    .into_iter()
                    .map(|l| (crate::diagnostics::DiagnosticSeverity::Info, l))
                    .collect(),
                plain: true,
            },
        });
    }

    /// Closes the cursor float when the cursor, buffer or text moved since it
    /// opened, or when `keep` is `false` (the mode left Normal).
    pub fn prune_cursor_float(&mut self, keep: bool) {
        let stale = match &self.cursor_float {
            None => return,
            Some(f) => {
                !keep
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
                }
            })
            .collect();
        let count = entries.len();
        let list = self.active_loclist_mut();
        list.set_entries(entries);
        list.set_title(Some("Diagnostics".to_owned()));
        self.open_quickfix_window(QfWindowKind::Location(self.active_window));
        count
    }
}
