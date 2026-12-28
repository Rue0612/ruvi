//! The images of one text box: the pasted ones, marked `[image N]` in the
//! text, and the files the text names by path.

use std::path::{Path, PathBuf};

use super::info::{self, Info};

/// Most images one message takes.
const MAX_IMAGES: usize = 8;
const FILE_SCHEME: &str = "file://";
const QUOTES: [char; 2] = ['\'', '"'];

/// What a box sends along with its text.
#[derive(Debug, Default)]
pub struct Attachments {
    /// Every image pasted into the box; `[image N]` is the `N`th. Kept after
    /// sending, so a text that comes back still finds them.
    pasted: Vec<PathBuf>,
    /// Explicit image paths put back by `ui/input/restore`.
    restored: Vec<PathBuf>,
    found: Vec<PathBuf>,
    notes: Vec<String>,
}

impl Attachments {
    /// Keeps a pasted file, and returns the mark to put in the text.
    pub fn add_pasted(&mut self, path: PathBuf) -> String {
        self.pasted.push(path);
        mark(self.pasted.len())
    }

    /// Puts back explicit image paths from `ui/input/restore`.
    pub fn restore(&mut self, paths: &[String]) {
        self.restored = paths.iter().map(PathBuf::from).collect();
    }

    /// Whether the box currently holds no attached or restored images.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.found.is_empty() && self.restored.is_empty()
    }

    /// Looks again at which images `text` carries.
    pub fn refresh(&mut self, text: &str, home: Option<&Path>, max_bytes: u64) {
        self.found.clear();
        self.notes.clear();
        let marked = self.pasted.iter().enumerate().filter_map(|(i, path)| {
            let label = format!("image {}", i + 1);
            text.contains(&mark(i + 1)).then(|| (label, path.clone()))
        });
        let named = named_paths(text, home).map(|path| {
            let name = path.file_name().unwrap_or_default();
            (name.to_string_lossy().into_owned(), path)
        });
        let restored = self.restored.iter().map(|path| {
            let name = path.file_name().unwrap_or_default();
            (name.to_string_lossy().into_owned(), path.clone())
        });
        for (label, path) in marked.chain(named).chain(restored).collect::<Vec<_>>() {
            if self.found.len() == MAX_IMAGES || self.found.contains(&path) {
                continue;
            }
            let Some(found) = info::inspect(&path, max_bytes) else {
                continue;
            };
            self.note(&label, &found);
            self.found.push(path);
        }
    }

    fn note(&mut self, label: &str, info: &Info) {
        self.notes.push(format!("{label} · {}", info.summary()));
    }

    /// One line for each image, shown under the text.
    #[must_use]
    pub fn notes(&self) -> &[String] {
        &self.notes
    }

    /// The files to send, leaving the box without any.
    pub fn take(&mut self) -> Vec<String> {
        self.notes.clear();
        self.restored.clear();
        let found = std::mem::take(&mut self.found);
        found.iter().map(|p| p.display().to_string()).collect()
    }
}

fn mark(number: usize) -> String {
    format!("[image {number}]")
}

/// The absolute paths in `text`: a whole line (a name may have spaces), or one
/// word of it, quoted or not, `~/` or `file://`.
fn named_paths<'a>(text: &'a str, home: Option<&'a Path>) -> impl Iterator<Item = PathBuf> + 'a {
    text.lines()
        .flat_map(|line| {
            let whole = std::iter::once(line.trim());
            whole.chain(line.split_whitespace())
        })
        .filter_map(move |word| as_path(word, home))
}

fn as_path(word: &str, home: Option<&Path>) -> Option<PathBuf> {
    let word = word.trim_matches(QUOTES);
    let word = word.strip_prefix(FILE_SCHEME).unwrap_or(word);
    if let Some(rest) = word.strip_prefix("~/") {
        return home.map(|home| home.join(rest));
    }
    let path = Path::new(word);
    path.is_absolute().then(|| path.to_path_buf())
}

#[cfg(test)]
#[path = "attach_tests.rs"]
mod tests;
