//! The images of one text box: the pasted ones, marked `[image N]` in the
//! text, and the files the text names by path.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use super::info::{self, Info, InspectError, shown_size};

/// Most images one message takes.
pub const MAX_IMAGES: usize = 8;
const FILE_SCHEME: &str = "file://";
const QUOTES: [char; 2] = ['\'', '"'];

/// What a box sends along with its text.
#[derive(Debug, Default)]
pub struct Attachments {
    /// Every image pasted into the box; `[image N]` is the `N`th. Kept after
    /// sending, so a text that comes back still finds them.
    pasted: Vec<PathBuf>,
    found: Vec<PathBuf>,
    notes: Vec<String>,
    warnings: Vec<String>,
    /// Cached `info::inspect` outcomes for candidate paths in the current
    /// draft, keyed by path and valid for `cached_max_bytes`.
    cache: HashMap<PathBuf, Result<Info, InspectError>>,
    cached_max_bytes: Option<u64>,
}

impl Attachments {
    /// Keeps a pasted file, and returns the mark to put in the text.
    pub fn add_pasted(&mut self, path: PathBuf) -> String {
        self.pasted.push(path);
        mark(self.pasted.len())
    }

    /// Whether the box already carries [`MAX_IMAGES`] attachments.
    #[must_use]
    pub fn is_full(&self) -> bool {
        self.found.len() >= MAX_IMAGES
    }

    /// Drops cached inspection results so subsequent refreshes re-read disk.
    pub fn clear_cache(&mut self) {
        self.cache.clear();
        self.cached_max_bytes = None;
    }

    /// Looks again at which images `text` carries.
    pub fn refresh(&mut self, text: &str, home: Option<&Path>, max_bytes: u64) {
        if self.cached_max_bytes != Some(max_bytes) {
            self.cache.clear();
            self.cached_max_bytes = Some(max_bytes);
        }
        self.found.clear();
        self.notes.clear();
        self.warnings.clear();
        let marked = self.pasted.iter().enumerate().filter_map(|(i, path)| {
            let label = format!("image {}", i + 1);
            text.contains(&mark(i + 1))
                .then(|| (label, path.clone(), true))
        });
        let named = named_paths(text, home).map(|path| {
            let name = path.file_name().unwrap_or_default();
            (name.to_string_lossy().into_owned(), path, false)
        });
        let mut seen = HashSet::new();
        for (label, path, is_marked) in marked.chain(named).collect::<Vec<_>>() {
            if !seen.insert(path.clone()) {
                continue;
            }
            match self.inspect_cached(&path, max_bytes) {
                Ok(found) => {
                    if self.found.len() >= MAX_IMAGES {
                        self.warnings.push(format!(
                            "{label} · skipped: at most {MAX_IMAGES} images per message"
                        ));
                        continue;
                    }
                    self.note(&label, &found);
                    self.found.push(path);
                }
                Err(err) => {
                    if let Some(reason) = warning_reason(&path, err, is_marked) {
                        self.warnings.push(format!("{label} · skipped: {reason}"));
                    }
                }
            }
        }
    }

    fn inspect_cached(&mut self, path: &Path, max_bytes: u64) -> Result<Info, InspectError> {
        if let Some(&cached) = self.cache.get(path) {
            return cached;
        }
        let inspected = info::inspect(path, max_bytes);
        self.cache.insert(path.to_path_buf(), inspected);
        inspected
    }

    fn note(&mut self, label: &str, info: &Info) {
        self.notes.push(format!("{label} · {}", info.summary()));
    }

    /// One line for each image, shown under the text.
    #[must_use]
    pub fn notes(&self) -> &[String] {
        &self.notes
    }

    /// One warning line for each skipped image, shown under the notes.
    #[must_use]
    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    /// The files to send, re-checked against disk and `max_bytes`, leaving the
    /// box without any attachments or cached inspections.
    pub fn take(&mut self, max_bytes: u64) -> Vec<String> {
        self.notes.clear();
        self.warnings.clear();
        self.clear_cache();
        let found = std::mem::take(&mut self.found);
        found
            .into_iter()
            .filter(|path| info::inspect(path, max_bytes).is_ok())
            .map(|path| path.display().to_string())
            .collect()
    }
}

fn warning_reason(path: &Path, err: InspectError, is_marked: bool) -> Option<String> {
    let image_ext = info::has_image_extension(path);
    match err {
        InspectError::NotFound => is_marked.then(|| "file could not be read".to_owned()),
        InspectError::Unreadable => {
            (is_marked || image_ext).then(|| "file could not be read".to_owned())
        }
        InspectError::TooLarge { bytes, max_bytes } => (is_marked || image_ext).then(|| {
            format!(
                "too large ({} > {})",
                shown_size(bytes),
                shown_size(max_bytes)
            )
        }),
        InspectError::ExtensionMismatch { kind } => Some(format!(
            "{} image does not match file extension",
            kind.name()
        )),
        InspectError::UnsupportedFormat => {
            if info::is_svg_extension(path) {
                Some("SVG is not supported".to_owned())
            } else if is_marked || image_ext {
                Some("unsupported image format (PNG, JPEG, GIF or WebP only)".to_owned())
            } else {
                None
            }
        }
    }
}

fn mark(number: usize) -> String {
    format!("[image {number}]")
}

/// The unique absolute paths in `text`, in first-seen order: a whole line (a
/// name may have spaces), or one word of it, quoted or not, `~/` or `file://`.
fn named_paths<'a>(text: &'a str, home: Option<&'a Path>) -> impl Iterator<Item = PathBuf> + 'a {
    let mut seen = HashSet::new();
    text.lines()
        .flat_map(|line| {
            let whole = std::iter::once(line.trim());
            whole.chain(line.split_whitespace())
        })
        .filter_map(move |word| as_path(word, home))
        .filter(move |path| seen.insert(path.clone()))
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
