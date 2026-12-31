//! Showing where things are: `:marks`, `:jumps`, `<C-g>` and `ga`.

use std::fmt::Write as _;
use std::path::PathBuf;

use ruvi_core::buffer::Buffer;
use ruvi_core::editor::BufferId;
use ruvi_core::layout::JumpEntry;
use ruvi_core::project::shown_from_cwd;
use unicode_segmentation::UnicodeSegmentation;

use super::registers::one_line;
use super::*;

const NO_NAME: &str = "[No Name]";
/// The marks after the global ones, in Neovim's order.
const LAST_MARKS: [char; 7] = ['"', '[', ']', '^', '.', '<', '>'];
/// A character up to here is written with four hexadecimal digits.
const LAST_SHORT_CODE: u32 = 0xffff;

/// The text of a line, as the lists show it.
fn line_text(buf: &Buffer, row: BufferRow) -> String {
    buf.line(row).map_or_else(
        || "-invalid-".to_owned(),
        |line| one_line(line.to_string().trim_end_matches('\n').trim_start()),
    )
}

/// What the lists say of a place: its line, or the name of another file.
/// `None` for a text without a file that is closed.
fn place_text(
    id: Option<BufferId>,
    path: Option<&Path>,
    row: BufferRow,
    editor: &EditorState,
) -> Option<String> {
    let active = editor.active_buffer();
    let here = id == Some(editor.active_buffer_id())
        || (path.is_some() && path == active.path().map(PathBuf::as_path));
    if here {
        return Some(line_text(active, row));
    }
    match path {
        Some(path) => Some(shown_from_cwd(path).display().to_string()),
        None => editor.buffer(id?).map(|_| NO_NAME.to_owned()),
    }
}

/// One row of `:marks`.
fn mark_row(name: char, editor: &EditorState) -> Option<String> {
    let (row, col, text) = if name.is_ascii_uppercase() || name.is_ascii_digit() {
        let mark = editor.global_mark(name)?;
        let text = place_text(mark.buffer_id, mark.path.as_deref(), mark.row, editor)?;
        (mark.row, mark.byte_col, text)
    } else {
        let buf = editor.active_buffer();
        let point = buf.mark(name)?;
        (point.row, point.byte_col, line_text(buf, point.row))
    };
    Some(format!("\n {name} {:6} {col:4} {text}", row.0 + 1))
}

/// Whether the newest jump is to the line the cursor is on: `<C-o>` skips it.
fn is_here(jump: &JumpEntry, editor: &EditorState) -> bool {
    jump.buffer_id == editor.active_buffer_id() && jump.row == editor.cursor_row_byte_col().0
}

/// The codes of `ch`, as Neovim writes them.
fn codes_of(ch: char) -> String {
    let code = u32::from(ch);
    match ch {
        '\0'..='\u{7f}' => {
            let shown = one_line(ch.encode_utf8(&mut [0; 4]));
            format!("<{shown}>  {code},  Hex {code:02x},  Octal {code:03o}")
        }
        _ if ch.is_control() => format!("<<{code:02x}>> {code}, Hex {code:04x}, Octal {code:o}"),
        _ if code <= LAST_SHORT_CODE => format!("<{ch}> {code}, Hex {code:04x}, Octal {code:o}"),
        _ => format!("<{ch}> {code}, Hex {code:08x}, Octal {code:o}"),
    }
}

impl ModalEngine {
    /// `:marks`: the marks, or those of `names`. They quote the text, so
    /// `:messages` doesn't keep them.
    pub(crate) fn show_marks(
        &mut self,
        names: &str,
        editor: &EditorState,
    ) -> Result<DispatchOutcome, ModalError> {
        let all = std::iter::once('\'')
            .chain('a'..='z')
            .chain('A'..='Z')
            .chain('0'..='9')
            .chain(LAST_MARKS);
        let rows: String = all
            .filter(|&name| names.is_empty() || names.contains(name))
            .filter_map(|name| mark_row(name, editor))
            .collect();
        if rows.is_empty() {
            return Err(ModalError::NoSuchFile(if names.is_empty() {
                "No marks set".to_owned()
            } else {
                format!("E283: No marks matching \"{names}\"")
            }));
        }
        self.status_message
            .prompt(format!("mark line  col file/text{rows}"));
        Ok(DispatchOutcome::Continue)
    }

    /// `:jumps`: where `<C-o>` and `<C-i>` go, with the steps to each.
    pub(crate) fn show_jumps(&mut self, editor: &EditorState) -> DispatchOutcome {
        let jumps = &editor.active_window().jumplist;
        let mut entries = jumps.entries();
        let mut position = jumps.position();
        if position == entries.len()
            && let Some((last, older)) = entries.split_last()
            && is_here(last, editor)
        {
            (entries, position) = (older, older.len());
        }
        let mut shown = " jump line  col file/text".to_owned();
        for (index, jump) in entries.iter().enumerate() {
            let place = place_text(Some(jump.buffer_id), jump.path.as_deref(), jump.row, editor);
            let Some(text) = place else {
                continue;
            };
            let _ = write!(
                shown,
                "\n{} {:2} {:5} {:4} {text}",
                if index == position { '>' } else { ' ' },
                index.abs_diff(position),
                jump.row.0 + 1,
                jump.byte_col,
            );
        }
        if position == entries.len() {
            shown.push_str("\n>");
        }
        self.status_message.prompt(shown);
        DispatchOutcome::Continue
    }

    /// `<C-g>`: the file and how far down the cursor is. The full path from
    /// `detail` 1, and the buffer's number from 2.
    pub(crate) fn show_file_info(
        &mut self,
        detail: usize,
        editor: &EditorState,
    ) -> DispatchOutcome {
        let buf = editor.active_buffer();
        let mut shown = match detail {
            0 | 1 => String::new(),
            _ => format!("buf {}: ", editor.active_buffer_id().0),
        };
        let name = buf.path().map_or_else(
            || NO_NAME.to_owned(),
            |path| match detail {
                0 => shown_from_cwd(path).display().to_string(),
                _ => path.display().to_string(),
            },
        );
        let _ = write!(shown, "\"{name}\" ");
        if buf.is_dirty() {
            shown.push_str("[Modified]");
        }
        if buf.readonly() {
            shown.push_str("[readonly]");
        }
        if buf.is_dirty() || buf.readonly() {
            shown.push(' ');
        }
        let lines = buf.len_lines();
        if buf.len_bytes() == 0 {
            shown.push_str("--No lines in buffer--");
        } else {
            let line = editor.cursor_row_byte_col().0.0 + 1;
            let plural = if lines == 1 { "" } else { "s" };
            let _ = write!(
                shown,
                "{lines} line{plural} --{}%--",
                line.saturating_mul(100) / lines
            );
        }
        self.status_message.show(shown);
        DispatchOutcome::Continue
    }

    /// `ga`: the codes of the character at the cursor, and of the marks
    /// that combine with it.
    pub(crate) fn show_char_code(&mut self, editor: &EditorState) -> DispatchOutcome {
        let (row, col) = editor.cursor_row_byte_col();
        let line = editor.active_buffer().line(row).map(|l| l.to_string());
        let grapheme = line
            .as_deref()
            .and_then(|line| line.trim_end_matches('\n').get(col..))
            .and_then(|rest| rest.graphemes(true).next())
            .unwrap_or_default();
        let mut shown = String::new();
        for (index, ch) in grapheme.chars().enumerate() {
            if index == 0 {
                shown.push_str(&codes_of(ch));
            } else {
                // Drawn on a blank, or it would combine with the `<`.
                let _ = write!(shown, " {}", codes_of(ch).replacen('<', "< ", 1));
            }
        }
        if shown.is_empty() {
            "NUL".clone_into(&mut shown);
        }
        self.status_message.show(shown);
        DispatchOutcome::Continue
    }
}
