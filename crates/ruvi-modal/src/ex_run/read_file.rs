//! `:r {file}`: the lines of a file below a line.

use std::io::ErrorKind;
use std::path::PathBuf;

use ruvi_core::io::MAX_NORMAL_FILE_BYTES;
use ruvi_core::project::shown_from_cwd;
use ruvi_core::sandbox::read_small;

use super::lines::{commit, insert_lines};
use super::named_files::in_home;
use super::programs::{as_lines, refuse_scratch};
use super::*;
use crate::ex::LineRange;

/// Some programs write it at the start of a file. It is no text.
const BYTE_ORDER_MARK: char = '\u{feff}';

/// The text at `path`. Only a plain file, as it is read at once: a pipe may
/// never end (decision 0075).
fn text_at(path: &Path) -> Result<String, ModalError> {
    let shown = shown_from_cwd(path).display().to_string();
    let bytes = read_small(path, MAX_NORMAL_FILE_BYTES).map_err(|err| {
        ModalError::NoSuchFile(match err.kind() {
            ErrorKind::NotFound => format!("E484: Can't open file {shown}"),
            ErrorKind::FileTooLarge => format!("{shown} is too big to put in another file"),
            _ => format!("E484: Can't open file {shown}: {err}"),
        })
    })?;
    String::from_utf8(bytes)
        .ok()
        .filter(|text| !text.contains('\0'))
        .ok_or_else(|| ModalError::NoSuchFile(format!("{shown} is not a text file")))
}

impl ModalEngine {
    /// Puts the lines of the file `name`, or of the one being edited as it is
    /// on disk, below the last line of `range`.
    pub(super) fn read_file(
        &mut self,
        range: Option<&LineRange>,
        name: Option<&str>,
        editor: &mut EditorState,
    ) -> Result<(), ModalError> {
        refuse_scratch(editor)?;
        let to = self.row_below(range, editor)?;
        let path = match name {
            Some(name) => in_home(name).unwrap_or_else(|| PathBuf::from(name)),
            None => editor
                .active_buffer()
                .path()
                .cloned()
                .ok_or_else(|| ModalError::NoSuchFile("E32: No file name".to_owned()))?,
        };
        let text = text_at(&path)?;
        let (shown, bytes) = (shown_from_cwd(&path).display().to_string(), text.len());
        let text = text.strip_prefix(BYTE_ORDER_MARK).unwrap_or(&text);
        let lines = as_lines(text.to_owned());
        let count = lines.as_ref().map_or(0, |text| text.split('\n').count());
        if let Some(text) = lines {
            let edit = insert_lines(&text, to, editor.active_buffer());
            commit(vec![edit], editor)?;
        }
        self.first_non_blank_of(to, editor);
        self.status_message
            .show(format!("\"{shown}\" {count}L, {bytes}B"));
        Ok(())
    }
}
