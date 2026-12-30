//! The messages of plugin diagnostics, and why a debugged program stopped,
//! drawn as virtual lines under the lines
//! they are about (decision 0054). Each is wrapped to the window, so none of
//! it is cut at the edge.

use std::collections::BTreeMap;
use std::sync::Arc;

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use super::{
    BufferId, EditorState, VirtualLine, VirtualLineKind, WindowState,
    ensure_cursor_visible_in_window,
};
use crate::buffer::Buffer;
use crate::coords::BufferRow;
use crate::diagnostics::{Diagnostic, DiagnosticSeverity, DiagnosticStore};
use crate::tx::BufferVersion;
use crate::visible_text::visible_grapheme;

/// Before the first line of a message, under the line's first character.
const LEAD: &str = "╰─ ";
/// Narrowest text a message wraps to before it gives up its indent.
const MIN_TEXT: usize = 20;
/// Column left free at the edge, for the blank that ends a block. Plain text
/// leaves it free too, so that both wrap the same.
const MARGIN: u16 = 1;
/// Most lines of one message.
const MAX_LINES: usize = 6;

/// What the lines under a window's lines are computed from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct LinesKey {
    buffer: BufferId,
    version: BufferVersion,
    plugin_generation: u64,
    /// The columns a message wraps to.
    cols: u16,
    tabstop: u8,
    problem: Option<(usize, String)>,
}

impl EditorState {
    /// Brings the messages drawn under lines up to date with the
    /// diagnostics, the text and the window sizes, keeping each cursor on
    /// screen. Call before drawing: plugins mark lines at any time.
    pub fn sync_diagnostic_lines(&mut self) {
        let window_ids = self.tab_pages[&self.active_tab].root.window_ids();
        for wid in window_ids {
            if let Some(win) = self.windows.get_mut(&wid)
                && let Some(buf) = self.buffers.get(&win.buffer_id)
                && refresh(
                    win,
                    buf,
                    &self.diagnostics,
                    Self::stop_problem(self.debug_view.as_ref(), buf),
                )
            {
                ensure_cursor_visible_in_window(win, buf);
            }
        }
    }
}

/// Computes again what `win` draws under its lines. Returns whether that
/// changed.
fn refresh(
    win: &mut WindowState,
    buf: &Buffer,
    store: &DiagnosticStore,
    problem: Option<(usize, String)>,
) -> bool {
    let key = LinesKey {
        buffer: win.buffer_id,
        version: buf.version(),
        plugin_generation: store.plugin_generation(),
        cols: win.viewport.0.saturating_sub(MARGIN),
        tabstop: win.options.tabstop,
        problem,
    };
    if win.diagnostic_lines_cache.as_ref() == Some(&key) {
        return false;
    }
    let problem = key.problem.clone();
    let size = (usize::from(key.cols), usize::from(key.tabstop));
    win.diagnostic_lines_cache = Some(key);

    if !store.has_plugin_sets(win.buffer_id) && problem.is_none() {
        if win.diagnostic_lines.is_empty() {
            return false;
        }
        win.diagnostic_lines = Arc::default();
        return true;
    }

    let found = store.plugin_diagnostics_for_buffer(win.buffer_id, buf);
    let mut lines = lines_under(&found, buf, size);
    if let Some((row, message)) = problem {
        let own = message_lines((row, DiagnosticSeverity::Error), "", &message, buf, size);
        // Right under the line, over what plugins say about it.
        lines
            .entry(BufferRow(row + 1))
            .or_default()
            .splice(0..0, own);
    }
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
    size: (usize, usize),
) -> BTreeMap<BufferRow, Vec<VirtualLine>> {
    let rope = buf.rope();
    let mut out: BTreeMap<BufferRow, Vec<VirtualLine>> = BTreeMap::new();
    for diagnostic in found.iter().filter(|d| d.from_plugin()) {
        let row = rope.byte_to_line(diagnostic.range.start.min(rope.len_bytes()));
        let prefix = format!("{} ", diagnostic.severity.prefix());
        let about = (row, diagnostic.severity);
        let lines = message_lines(about, &prefix, &diagnostic.message, buf, size);
        out.entry(BufferRow(row + 1)).or_default().extend(lines);
    }
    out
}

/// `message` after `prefix`, wrapped to a window `width` columns wide.
fn message_lines(
    (row, severity): (usize, DiagnosticSeverity),
    prefix: &str,
    message: &str,
    buf: &Buffer,
    (width, tabstop): (usize, usize),
) -> Vec<VirtualLine> {
    let full = format!("{LEAD}{prefix}");
    let (first, before) = if width > full.width() {
        (full, LEAD.width())
    } else {
        (prefix.to_owned(), 0)
    };
    let lead = first.width();
    let more = " ".repeat(lead);
    let mut indent = indent_of(buf.rope().line(row).chars(), tabstop.max(1));
    if indent + lead + MIN_TEXT > width {
        indent = 0;
    }
    let text_width = width.saturating_sub(indent + lead).max(1);
    let mut wrapped = Vec::new();
    for line in message.lines() {
        let remaining = MAX_LINES - wrapped.len();
        if remaining == 0 {
            break;
        }
        wrap_into(line.trim_end(), text_width, remaining, &mut wrapped);
    }
    let longest = wrapped.iter().map(|text| text.width()).max().unwrap_or(0);
    let cells = |count: usize| u16::try_from(count).unwrap_or(0);
    let kind = VirtualLineKind::Diagnostic {
        indent: cells(indent),
        lead: cells(before),
        width: cells(lead - before + longest),
        severity,
    };
    let lines = wrapped.into_iter().enumerate();
    let lines = lines.map(|(at, text)| VirtualLine {
        text: format!("{}{text}", if at == 0 { &first } else { &more }),
        kind,
    });
    lines.collect()
}

/// Display columns of the blanks a line starts with.
fn indent_of(line: impl Iterator<Item = char>, tabstop: usize) -> usize {
    line.take_while(|&c| c == ' ' || c == '\t')
        .fold(0, |col, c| match c {
            '\t' => col + tabstop - col % tabstop,
            _ => col + 1,
        })
}

/// Appends up to `max_lines` wrapped lines of `text` into `out`, breaking
/// after a space where there is one. Invisible characters show as their codes.
fn wrap_into(text: &str, width: usize, max_lines: usize, out: &mut Vec<String>) {
    if max_lines == 0 {
        return;
    }
    let limit = out.len().saturating_add(max_lines);
    let mut line = String::new();
    let mut line_width = 0usize;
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
        if !line.is_empty() && line_width + shown.trim_end().width() > width {
            out.push(line.trim_end().to_owned());
            if out.len() >= limit {
                return;
            }
            line.clear();
            line_width = 0;
        }
        for grapheme in shown.graphemes(true) {
            let g_width = grapheme.width();
            if !line.is_empty() && line_width + g_width > width && grapheme != " " {
                out.push(line.trim_end().to_owned());
                if out.len() >= limit {
                    return;
                }
                line.clear();
                line_width = 0;
            }
            line.push_str(grapheme);
            line_width += g_width;
        }
    }
    if out.len() < limit {
        out.push(line.trim_end().to_owned());
    }
}

/// `text` on lines of `width` columns, broken after a space where there is
/// one. Invisible characters show as their codes.
#[cfg(test)]
fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut out = Vec::new();
    wrap_into(text, width, usize::MAX, &mut out);
    out
}

#[cfg(test)]
#[path = "diagnostic_lines_tests.rs"]
mod tests;
