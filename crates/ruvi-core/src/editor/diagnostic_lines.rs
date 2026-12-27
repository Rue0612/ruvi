//! The messages of plugin diagnostics, drawn as virtual lines under the lines
//! they are about (decision 0054). Each is wrapped to the window, so none of
//! it is cut at the edge.

use std::collections::BTreeMap;
use std::sync::Arc;

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use super::{
    EditorState, VirtualLine, VirtualLineKind, WindowState, ensure_cursor_visible_in_window,
};
use crate::buffer::Buffer;
use crate::coords::BufferRow;
use crate::diagnostics::{Diagnostic, DiagnosticStore};
use crate::visible_text::visible_grapheme;

/// Before the first line of a message, under the line's first character.
const LEAD: &str = "╰─ ";
/// Before continuation lines when [`LEAD`] and a severity prefix are shown.
const MORE: &str = "      ";
/// Before continuation lines when only the severity prefix is shown.
const COMPACT_MORE: &str = "   ";
/// Narrowest text a message wraps to before it gives up its indent.
const MIN_TEXT: usize = 20;
/// Most lines of one message.
const MAX_LINES: usize = 6;

impl EditorState {
    /// Brings the plugin messages drawn under lines up to date with the
    /// diagnostics, the text and the window sizes, keeping each cursor on
    /// screen. Call before drawing: plugins mark lines at any time.
    pub fn sync_diagnostic_lines(&mut self) {
        for win in self.windows.values_mut() {
            if let Some(buf) = self.buffers.get(&win.buffer_id)
                && refresh(win, buf, &self.diagnostics)
            {
                ensure_cursor_visible_in_window(win, buf);
            }
        }
    }
}

/// Computes again what `win` draws under its lines. Returns whether that
/// changed.
fn refresh(win: &mut WindowState, buf: &Buffer, store: &DiagnosticStore) -> bool {
    let found = if store.has_plugin_sets(win.buffer_id) {
        store.for_buffer(win.buffer_id, buf)
    } else if win.diagnostic_lines.is_empty() {
        return false;
    } else {
        Vec::new()
    };
    let size = (
        usize::from(win.viewport.0),
        usize::from(win.options.tabstop),
    );
    let lines = lines_under(&found, buf, size);
    let changed = *win.diagnostic_lines != lines;
    if changed {
        win.diagnostic_lines = Arc::new(lines);
    }
    changed
}

/// The messages of the plugin diagnostics in `found`, by the row each is
/// drawn above: the one after the line it starts on.
fn lines_under(
    found: &[Diagnostic],
    buf: &Buffer,
    (width, tabstop): (usize, usize),
) -> BTreeMap<BufferRow, Vec<VirtualLine>> {
    let rope = buf.rope();
    let mut out: BTreeMap<BufferRow, Vec<VirtualLine>> = BTreeMap::new();
    for diagnostic in found.iter().filter(|d| d.from_plugin()) {
        let row = rope.byte_to_line(diagnostic.range.start.min(rope.len_bytes()));
        let prefix = diagnostic.severity.prefix();
        let full_first = format!("{LEAD}{prefix} ");
        let (first, more) = if width > full_first.width() {
            (full_first, MORE)
        } else {
            (format!("{prefix} "), COMPACT_MORE)
        };
        let lead = first.width();
        let mut indent = indent_of(rope.line(row).chars(), tabstop.max(1));
        if indent + lead + MIN_TEXT > width {
            indent = 0;
        }
        let text_width = width.saturating_sub(indent + lead).max(1);
        let kind = VirtualLineKind::Diagnostic {
            indent: u16::try_from(indent).unwrap_or(0),
            severity: diagnostic.severity,
        };
        let wrapped = diagnostic
            .message
            .lines()
            .flat_map(|line| wrap(line.trim_end(), text_width))
            .take(MAX_LINES)
            .enumerate()
            .map(|(at, text)| VirtualLine {
                text: format!("{}{text}", if at == 0 { first.as_str() } else { more }),
                kind,
            });
        out.entry(BufferRow(row + 1)).or_default().extend(wrapped);
    }
    out
}

/// Display columns of the blanks a line starts with.
fn indent_of(line: impl Iterator<Item = char>, tabstop: usize) -> usize {
    line.take_while(|&c| c == ' ' || c == '\t')
        .fold(0, |col, c| match c {
            '\t' => col + tabstop - col % tabstop,
            _ => col + 1,
        })
}

/// `text` on lines of `width` columns, broken after a space where there is
/// one. Invisible characters show as their codes.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut line = String::new();
    for word in text.split_inclusive(' ') {
        let shown: String = word
            .graphemes(true)
            .map(|g| {
                if g == "\t" {
                    " ".into()
                } else {
                    visible_grapheme(g)
                }
            })
            .collect();
        if !line.is_empty() && line.width() + shown.trim_end().width() > width {
            out.push(line.trim_end().to_owned());
            line.clear();
        }
        for grapheme in shown.graphemes(true) {
            if !line.is_empty() && line.width() + grapheme.width() > width && grapheme != " " {
                out.push(line.trim_end().to_owned());
                line.clear();
            }
            line.push_str(grapheme);
        }
    }
    out.push(line.trim_end().to_owned());
    out
}

#[cfg(test)]
#[path = "diagnostic_lines_tests.rs"]
mod tests;
