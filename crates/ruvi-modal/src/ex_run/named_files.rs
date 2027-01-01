//! Going to a file by its name: `:b` among the open ones, and `gf` / `gF`
//! by what the text under the cursor says.

use std::path::PathBuf;

use ruvi_core::coords::BufferPoint;
use ruvi_core::editor::BufferId;
use ruvi_core::project::shown_from_cwd;

use super::*;

/// Characters of a file name besides letters and digits (Vim's `isfname`).
const NAME_SYMBOLS: &str = "/.-_+,#$%~=";
/// Characters that end a sentence, not a file name.
const AFTER_A_NAME: [char; 5] = ['.', ',', ':', ';', '!'];

/// A file name in a line of text.
#[derive(Debug, PartialEq, Eq)]
struct NamedFile {
    name: String,
    /// The number after the name, as in `main.rs:12`.
    line: Option<usize>,
}

impl ModalEngine {
    /// `:b`: the open file with this number, or with this in its name.
    pub(crate) fn go_to_open_file(
        &mut self,
        which: Option<&str>,
        editor: &mut EditorState,
    ) -> Result<DispatchOutcome, ModalError> {
        let id = match which {
            None | Some("%") => editor.active_buffer_id(),
            Some("#") => editor
                .active_window()
                .alternate_buffer
                .ok_or_else(|| ModalError::NoSuchFile("E23: No alternate file".to_owned()))?,
            Some(text) => find_open_file(text, editor)?,
        };
        if id != editor.active_buffer_id() {
            self.exit_visual_on_focus_change();
            editor.record_jump();
            editor.go_to_buffer(id);
            self.sync_search_highlights(editor, None);
        }
        Ok(DispatchOutcome::Continue)
    }

    /// `gf`, and `gF` when `with_line`: opens the file named at the cursor.
    pub(crate) fn open_named_file(
        &mut self,
        with_line: bool,
        editor: &mut EditorState,
    ) -> Result<DispatchOutcome, ModalError> {
        let (row, col) = editor.cursor_row_byte_col();
        let line = editor.active_buffer().line(row).map(|l| l.to_string());
        let named = line
            .and_then(|line| named_file(&line, col))
            .ok_or_else(|| ModalError::NoSuchFile("E446: No file name under cursor".to_owned()))?;
        let path = places_of(&named.name, editor)
            .into_iter()
            .find(|path| path.is_file())
            .ok_or_else(|| {
                ModalError::NoSuchFile(format!("E447: Can't find file \"{}\"", named.name))
            })?;
        self.exit_visual_on_focus_change();
        editor.record_jump();
        self.open_file_and_warn(editor, &path)?;
        if let Some(line) = named.line.filter(|_| with_line) {
            let last = editor.active_buffer().len_lines();
            let row = BufferRow(line.clamp(1, last) - 1);
            let start = editor
                .active_buffer()
                .point_to_char(BufferPoint::new(row, 0));
            editor.set_cursor(start);
        }
        self.sync_search_highlights(editor, None);
        Ok(DispatchOutcome::Continue)
    }
}

/// The path that `~/name` stands for.
pub(super) fn in_home(name: &str) -> Option<PathBuf> {
    let rest = name.strip_prefix("~/")?;
    Some(PathBuf::from(std::env::var_os("HOME")?).join(rest))
}

/// Where a file called `name` may be: beside the open file, then in the
/// working directory.
fn places_of(name: &str, editor: &EditorState) -> Vec<PathBuf> {
    if let Some(path) = in_home(name) {
        return vec![path];
    }
    let beside = editor.active_buffer().path().and_then(|path| path.parent());
    beside
        .map(|folder| folder.join(name))
        .into_iter()
        .chain([PathBuf::from(name)])
        .collect()
}

/// The name at byte `col` of `line`, or the first one after it.
fn named_file(line: &str, col: usize) -> Option<NamedFile> {
    let in_name = |ch: char| ch.is_alphanumeric() || NAME_SYMBOLS.contains(ch);
    let (before, after) = line.split_at_checked(col)?;
    let start = if after.starts_with(in_name) {
        before.trim_end_matches(in_name).len()
    } else {
        col + after.find(in_name)?
    };
    let rest = &line[start..];
    let end = rest.find(|ch| !in_name(ch)).unwrap_or(rest.len());
    let name = match rest[..end].trim_end_matches(AFTER_A_NAME) {
        "" => &rest[..end],
        name => name,
    };
    Some(NamedFile {
        name: name.to_owned(),
        line: number_after(&rest[end..]),
    })
}

/// The number after a name: `:12`, `(12)`, ` line 12`.
fn number_after(text: &str) -> Option<usize> {
    let text = text.trim_start();
    let text = text
        .strip_prefix("line ")
        .or_else(|| text.strip_prefix(|ch: char| !ch.is_alphanumeric()))
        .unwrap_or(text)
        .trim_start();
    let end = text.find(|ch: char| !ch.is_ascii_digit());
    text[..end.unwrap_or(text.len())].parse().ok()
}

/// The one open file that `text` names. Vim's rule: a part of the name is
/// enough when it is in one name only; else it must start a name, end it, or
/// be all of it.
fn find_open_file(text: &str, editor: &EditorState) -> Result<BufferId, ModalError> {
    if text.bytes().all(|b| b.is_ascii_digit()) {
        return editor
            .listed_buffer_ids()
            .find(|id| id.0.to_string() == text)
            .ok_or_else(|| ModalError::NoSuchFile(format!("E86: Buffer {text} does not exist")));
    }
    let names: Vec<(BufferId, [String; 2])> = editor
        .listed_buffer_ids()
        .filter_map(|id| {
            let path = editor.buffer(id)?.path()?;
            let shown = shown_from_cwd(path).to_string_lossy().into_owned();
            Some((id, [shown, path.to_string_lossy().into_owned()]))
        })
        .collect();
    let rules: [fn(&str, &str) -> bool; 4] = [
        |name, text| name.contains(text),
        |name, text| name.starts_with(text),
        |name, text| name.ends_with(text),
        |name, text| name == text,
    ];
    let mut found_many = false;
    for rule in rules {
        let mut matches = names
            .iter()
            .filter(|(_, names)| names.iter().any(|name| rule(name, text)));
        match (matches.next(), matches.next()) {
            (Some((id, _)), None) => return Ok(*id),
            (Some(_), Some(_)) => found_many = true,
            (None, _) => {}
        }
    }
    Err(ModalError::NoSuchFile(if found_many {
        format!("E93: More than one match for {text}")
    } else {
        format!("E94: No matching buffer for {text}")
    }))
}

#[cfg(test)]
#[path = "named_files_tests.rs"]
mod tests;
