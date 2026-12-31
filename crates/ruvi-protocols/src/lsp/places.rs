//! The places a server names, as rows, byte columns and line previews.

use std::collections::HashMap;
use std::path::PathBuf;

use lsp_types::Location;
use ropey::Rope;
use ruvi_core::io::MAX_NORMAL_FILE_BYTES;
use ruvi_core::sandbox::read_small;

use super::PositionEncoding;
use super::navigate::{MAX_LOCATIONS, NavLocation};
use super::position::position_to_byte;
use super::uri::uri_to_path;

/// Longest preview kept for a location, in bytes.
const MAX_PREVIEW: usize = 200;

/// The texts of the files an answer names, each read once.
pub(super) struct Texts(HashMap<PathBuf, Option<Rope>>);

impl Texts {
    /// `own` is the file the request came from, with its current text (the
    /// disk copy may be older).
    pub(super) fn new(own: &(PathBuf, Rope)) -> Self {
        Self(HashMap::from([(own.0.clone(), Some(own.1.clone()))]))
    }

    /// The path of `uri` and its text. `None` when it can't be read.
    pub(super) fn of(&mut self, uri: &lsp_types::Uri) -> Option<(PathBuf, &Rope)> {
        let path = uri_to_path(uri)?;
        let path = std::path::absolute(&path).unwrap_or(path);
        let text = self.0.entry(path.clone()).or_insert_with(|| {
            let text = read_small(&path, MAX_NORMAL_FILE_BYTES).ok()?;
            Some(Rope::from_str(std::str::from_utf8(&text).ok()?))
        });
        Some((path, text.as_ref()?))
    }
}

/// Rows, byte columns and line previews for `found`. `own` is the file the
/// request came from, with its current text (the disk copy may be older).
pub(super) fn convert(
    found: &[Location],
    encoding: PositionEncoding,
    own: &(PathBuf, Rope),
) -> Vec<NavLocation> {
    let mut texts = Texts::new(own);
    let mut out = Vec::new();
    for location in found.iter().take(MAX_LOCATIONS) {
        let Some((path, text)) = texts.of(&location.uri) else {
            continue;
        };
        let byte = position_to_byte(text, location.range.start, encoding);
        let row = text.byte_to_line(byte);
        let line_start = text.line_to_byte(row);
        let line = text.line(row).to_string();
        out.push(NavLocation {
            path,
            row,
            col: byte - line_start,
            preview: preview(&line),
        });
    }
    out.sort_by(|a, b| (&a.path, a.row, a.col).cmp(&(&b.path, b.row, b.col)));
    out.dedup();
    out
}

fn preview(line: &str) -> String {
    let line = line.trim();
    let mut end = line.len().min(MAX_PREVIEW);
    while !line.is_char_boundary(end) {
        end -= 1;
    }
    line[..end].to_owned()
}
