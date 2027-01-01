//! The images of one text box: the pasted ones, marked `[image N]` in the
//! text, and the files the text names by path.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use super::info::{self, Info, Problem};

/// Most images one message takes.
const MAX_IMAGES: usize = 8;
/// Most problems told one by one: a pasted text can name many files.
const MAX_PROBLEMS: usize = 3;
const FILE_SCHEME: &str = "file://";
const QUOTES: [char; 2] = ['\'', '"'];

/// What a box sends along with its text.
#[derive(Debug, Default)]
pub struct Attachments {
    /// Every image pasted into the box; `[image N]` is the `N`th. Kept after
    /// sending, so a text that comes back still finds them.
    pasted: Vec<PathBuf>,
    /// What to send, each with its name on screen.
    found: Vec<(String, PathBuf)>,
    notes: Vec<String>,
    problems: Vec<String>,
    /// Cached `info::inspect` outcomes for candidate paths in the current
    /// draft, keyed by path and valid for `cached_max_bytes`.
    cache: HashMap<PathBuf, Result<Info, Problem>>,
    cached_max_bytes: Option<u64>,
}

/// What [`Attachments::take`] gives.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Taken {
    /// The files to send.
    pub files: Vec<String>,
    /// Why others, shown as going until now, don't go.
    pub dropped: Vec<String>,
}

impl Attachments {
    /// Keeps a pasted file, and returns the mark to put in the text.
    pub fn add_pasted(&mut self, path: PathBuf) -> String {
        self.pasted.push(path);
        mark(self.pasted.len())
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
        let marked = self.pasted.iter().enumerate().filter_map(|(i, path)| {
            let label = format!("image {}", i + 1);
            text.contains(&mark(i + 1)).then(|| (label, path.clone()))
        });
        let named = named_paths(text, home).map(|path| (name_of(&path), path));
        let mut seen = HashSet::new();
        let mut problems = Vec::new();
        let mut too_many = false;
        for (label, path) in marked.chain(named).collect::<Vec<_>>() {
            if !seen.insert(path.clone()) {
                continue;
            }
            match self.inspect_cached(&path, max_bytes) {
                Ok(_) if self.found.len() == MAX_IMAGES => {
                    too_many = true;
                    break;
                }
                Ok(info) => {
                    self.notes.push(format!("{label} · {}", info.summary()));
                    self.found.push((label, path));
                }
                Err(problem) if worth_telling(problem, &path) => {
                    problems.push(not_sent(&label, problem));
                }
                Err(_) => {}
            }
        }
        // A path taken out of the text and put back is looked at again.
        self.cache.retain(|path, _| seen.contains(path));
        self.problems = few(problems);
        if too_many {
            self.problems
                .push(format!("a message takes only {MAX_IMAGES} images"));
        }
    }

    fn inspect_cached(&mut self, path: &Path, max_bytes: u64) -> Result<Info, Problem> {
        if let Some(&cached) = self.cache.get(path) {
            return cached;
        }
        let inspected = info::inspect(path, max_bytes);
        // A missing file may be there at the next key, and looking is cheap.
        if inspected != Err(Problem::Missing) {
            self.cache.insert(path.to_path_buf(), inspected);
        }
        inspected
    }

    /// One line for each image, shown under the text.
    #[must_use]
    pub fn notes(&self) -> &[String] {
        &self.notes
    }

    /// Why images that the text names don't go, one line each, shown under
    /// the notes.
    #[must_use]
    pub fn problems(&self) -> &[String] {
        &self.problems
    }

    /// The files to send, re-checked against disk and `max_bytes`, leaving the
    /// box without any attachments or cached inspections.
    pub fn take(&mut self, max_bytes: u64) -> Taken {
        self.notes.clear();
        self.problems.clear();
        self.clear_cache();
        let mut taken = Taken::default();
        for (label, path) in std::mem::take(&mut self.found) {
            match info::inspect(&path, max_bytes) {
                Ok(_) => taken.files.push(path.display().to_string()),
                Err(problem) => taken.dropped.push(not_sent(&label, problem)),
            }
        }
        taken
    }
}

fn name_of(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

fn not_sent(label: &str, problem: Problem) -> String {
    format!("{label} · not sent: {problem}")
}

/// Whether `problem` is about an image the user meant to send. A path with
/// spaces can be a whole line of prose that ends in a file's name, so only a
/// file that is there counts.
fn worth_telling(problem: Problem, path: &Path) -> bool {
    match problem {
        Problem::OtherName => false,
        Problem::Missing | Problem::OtherFormat | Problem::Unreadable(_) => {
            !path.to_string_lossy().contains(char::is_whitespace)
        }
        _ => true,
    }
}

/// The first [`MAX_PROBLEMS`] lines, and how many more there are.
fn few(mut problems: Vec<String>) -> Vec<String> {
    let more = problems.len().saturating_sub(MAX_PROBLEMS);
    if more > 0 {
        problems.truncate(MAX_PROBLEMS);
        let images = if more == 1 { "image" } else { "images" };
        problems.push(format!("{more} more {images} not sent"));
    }
    problems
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
