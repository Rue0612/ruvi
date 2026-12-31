//! Project-wide text search engine (T3.3, `<leader>sg`).
//!
//! Searches the files of a [`FileIndex`] (so ignore rules and hidden-file
//! handling are shared with the file picker and the tree) for a literal string.
//! Of the open files (`<leader>s/`) it searches the text in the editor.
//! Nothing runs until a query is given. The search is plain and bounded: files
//! over [`MAX_FILE_BYTES`], files that look binary and files that are not UTF-8
//! are skipped, and the result list stops at [`MAX_HITS`].

use std::borrow::Cow;

use ruvi_core::sandbox::read_small;

use crate::file_index::FileIndex;

/// Most matching lines a search returns.
pub const MAX_HITS: usize = 1000;
/// Larger files are not searched.
pub const MAX_FILE_BYTES: u64 = 1024 * 1024;
/// Longest line text kept for display, in bytes.
const MAX_TEXT_BYTES: usize = 300;
/// A file is binary when a NUL byte shows up in its first bytes.
const BINARY_PROBE: usize = 8192;

/// A literal query with smart case: an uppercase letter makes it case-sensitive,
/// otherwise ASCII letters match in either case.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Needle {
    text: String,
    sensitive: bool,
    /// Matches only where the text is a whole word.
    word: bool,
}

impl Needle {
    /// Builds a needle; `None` when `query` is empty.
    #[must_use]
    pub fn new(query: &str) -> Option<Self> {
        if query.is_empty() {
            return None;
        }
        let sensitive = query.chars().any(char::is_uppercase);
        let text = if sensitive {
            query.to_owned()
        } else {
            query.to_ascii_lowercase()
        };
        Some(Self {
            text,
            sensitive,
            word: false,
        })
    }

    /// The same needle, matching whole words only.
    #[must_use]
    pub fn whole_word(mut self) -> Self {
        self.word = true;
        self
    }

    /// `true` when `longer` can only match lines that `self` also matches, so a
    /// search for `longer` may be limited to the files `self` found.
    #[must_use]
    pub fn narrows_to(&self, longer: &Self) -> bool {
        !self.word && self.sensitive == longer.sensitive && longer.text.contains(&self.text)
    }

    /// Byte offset of the first match in `line`.
    #[must_use]
    pub fn find(&self, line: &str) -> Option<usize> {
        if !self.word {
            return self.find_text(line);
        }
        let mut from = 0;
        while let Some(at) = self.find_text(&line[from..]).map(|at| from + at) {
            if is_whole_word(line, at, self.text.len()) {
                return Some(at);
            }
            from = at + line[at..].chars().next().map_or(1, char::len_utf8);
        }
        None
    }

    fn find_text(&self, line: &str) -> Option<usize> {
        if self.sensitive {
            line.find(&self.text)
        } else {
            // ASCII lowercasing keeps byte offsets intact without allocating.
            find_ascii_ignore_case(line.as_bytes(), self.text.as_bytes())
        }
    }

    /// Length in bytes of a match.
    #[must_use]
    pub fn len(&self) -> usize {
        self.text.len()
    }

    /// Never empty; present for the `len` convention.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }
}

/// Whether the `len` bytes at `at` have no word character on either side.
fn is_whole_word(line: &str, at: usize, len: usize) -> bool {
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    !line[..at].chars().next_back().is_some_and(is_word)
        && !line[at + len..].chars().next().is_some_and(is_word)
}

/// Zero-allocation ASCII case-insensitive substring search returning the first
/// matching byte offset. `needle` must already be ASCII-lowercased.
fn find_ascii_ignore_case(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    let (&first, rest) = needle.split_first()?;
    let limit = haystack.len().checked_sub(needle.len())?;
    let first_upper = first.to_ascii_uppercase();
    if first == first_upper {
        for i in 0..=limit {
            if haystack[i] == first && haystack[i + 1..i + needle.len()].eq_ignore_ascii_case(rest)
            {
                return Some(i);
            }
        }
    } else {
        for i in 0..=limit {
            let b = haystack[i];
            if (b == first || b == first_upper)
                && haystack[i + 1..i + needle.len()].eq_ignore_ascii_case(rest)
            {
                return Some(i);
            }
        }
    }
    None
}

/// One matching line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GrepHit {
    /// Index of the file in the [`FileIndex`].
    pub file: usize,
    /// 0-based line.
    pub row: usize,
    /// 0-based byte column of the match in the original line.
    pub col: usize,
    /// The line with leading whitespace removed, cut to a sane length.
    pub text: String,
    /// Byte offset of the match inside `text`, when it is still visible there.
    pub match_start: Option<usize>,
}

/// The outcome of one search.
#[derive(Clone, Debug, Default)]
pub struct GrepResults {
    /// Matching lines, in file then line order.
    pub hits: Vec<GrepHit>,
    /// Indices of the files that have at least one hit.
    pub files: Vec<usize>,
    /// `true` when the search stopped at [`MAX_HITS`].
    pub truncated: bool,
}

fn read_text(path: &std::path::Path) -> Option<String> {
    let bytes = read_small(path, MAX_FILE_BYTES).ok()?;
    if bytes[..bytes.len().min(BINARY_PROBE)].contains(&0) {
        return None;
    }
    String::from_utf8(bytes).ok()
}

fn display_text(line: &str, col: usize, len: usize) -> (String, Option<usize>) {
    let trimmed = line.trim_start();
    let skipped = line.len() - trimmed.len();
    let mut end = trimmed.len().min(MAX_TEXT_BYTES);
    while !trimmed.is_char_boundary(end) {
        end -= 1;
    }
    let start = col.checked_sub(skipped).filter(|s| s + len <= end);
    (trimmed[..end].trim_end().to_owned(), start)
}

/// Searches `index` for `needle`. With `only` set, just those file indices are
/// searched (used to narrow a previous search).
#[must_use]
pub fn search(index: &FileIndex, needle: &Needle, only: Option<&[usize]>) -> GrepResults {
    search_cancellable(index, needle, only, || false).unwrap_or_default()
}

/// Searches `index` for `needle`, checking `cancelled` between files and
/// periodically within large files, returning `None` early when superseded.
#[must_use]
pub fn search_cancellable(
    index: &FileIndex,
    needle: &Needle,
    only: Option<&[usize]>,
    cancelled: impl Fn() -> bool,
) -> Option<GrepResults> {
    let mut out = GrepResults::default();
    let all: Vec<usize>;
    let candidates: &[usize] = if let Some(only) = only {
        only
    } else {
        all = (0..index.len()).collect();
        &all
    };
    for &file in candidates {
        if cancelled() {
            return None;
        }
        if let Some(open) = index.open_text(file) {
            let lines = open.lines().map(Cow::from);
            search_lines(lines, file, needle, &mut out, &cancelled)?;
        } else if let Some(text) = index.path(file).and_then(|path| read_text(&path)) {
            let lines = text.lines().map(Cow::from);
            search_lines(lines, file, needle, &mut out, &cancelled)?;
        }
        if out.truncated {
            break;
        }
    }
    Some(out)
}

/// Adds the matching `lines` of `file` to `out`; `None` when superseded.
fn search_lines<'a>(
    lines: impl Iterator<Item = Cow<'a, str>>,
    file: usize,
    needle: &Needle,
    out: &mut GrepResults,
    cancelled: &impl Fn() -> bool,
) -> Option<()> {
    let mut found = false;
    for (row, line) in lines.enumerate() {
        if row > 0 && row.trailing_zeros() >= 8 && cancelled() {
            return None;
        }
        let Some(col) = needle.find(&line) else {
            continue;
        };
        if out.hits.len() >= MAX_HITS {
            out.truncated = true;
            break;
        }
        if !found {
            found = true;
            out.files.push(file);
        }
        let (text, match_start) = display_text(&line, col, needle.len());
        out.hits.push(GrepHit {
            file,
            row,
            col,
            text,
            match_start,
        });
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn project() -> (tempfile::TempDir, FileIndex) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(root.join("src/a.rs"), "fn main() {\n    let Foo = 1;\n}\n").unwrap();
        fs::write(root.join("src/b.rs"), "// foo and FOO\nnothing\n").unwrap();
        fs::write(root.join("bin.dat"), b"foo\0bar").unwrap();
        fs::write(root.join("latin1.txt"), b"foo \xe9").unwrap();
        fs::write(root.join(".gitignore"), "skipped.txt\n").unwrap();
        fs::write(root.join("skipped.txt"), "foo\n").unwrap();
        let index = FileIndex::scan(root, false);
        (dir, index)
    }

    fn rows(r: &GrepResults, index: &FileIndex) -> Vec<(String, usize, usize)> {
        r.hits
            .iter()
            .map(|h| (index.file(h.file).unwrap().to_owned(), h.row, h.col))
            .collect()
    }

    #[test]
    fn empty_query_has_no_needle() {
        assert!(Needle::new("").is_none());
    }

    #[test]
    fn lowercase_query_ignores_case_and_uppercase_is_exact() {
        let (_d, index) = project();
        let r = search(&index, &Needle::new("foo").unwrap(), None);
        assert_eq!(
            rows(&r, &index),
            [("src/a.rs".to_owned(), 1, 8), ("src/b.rs".to_owned(), 0, 3)]
        );
        let r = search(&index, &Needle::new("FOO").unwrap(), None);
        assert_eq!(rows(&r, &index), [("src/b.rs".to_owned(), 0, 3 + 8)]);
    }

    #[test]
    fn skips_binary_non_utf8_and_ignored_files() {
        let (_d, index) = project();
        let r = search(&index, &Needle::new("foo").unwrap(), None);
        assert!(
            r.files
                .iter()
                .all(|&f| index.file(f).unwrap().starts_with("src/"))
        );
    }

    #[test]
    fn text_is_trimmed_and_match_offset_follows() {
        let (_d, index) = project();
        let r = search(&index, &Needle::new("Foo").unwrap(), None);
        assert_eq!(r.hits.len(), 1);
        let hit = &r.hits[0];
        assert_eq!(hit.text, "let Foo = 1;");
        assert_eq!(hit.match_start, Some(4));
    }

    #[test]
    fn narrowing_searches_only_previous_files() {
        let (_d, index) = project();
        let first = Needle::new("fo").unwrap();
        let second = Needle::new("foo and").unwrap();
        assert!(first.narrows_to(&second));
        assert!(!second.narrows_to(&first));
        assert!(!first.narrows_to(&Needle::new("Foo").unwrap()));
        let r1 = search(&index, &first, None);
        let r2 = search(&index, &second, Some(&r1.files));
        assert_eq!(rows(&r2, &index), [("src/b.rs".to_owned(), 0, 3)]);
    }

    #[test]
    fn stops_at_the_hit_limit() {
        let dir = tempfile::tempdir().unwrap();
        let body = "x\n".repeat(MAX_HITS + 50);
        fs::write(dir.path().join("big.txt"), body).unwrap();
        let index = FileIndex::scan(dir.path(), false);
        let r = search(&index, &Needle::new("x").unwrap(), None);
        assert_eq!(r.hits.len(), MAX_HITS);
        assert!(r.truncated);
    }

    #[test]
    fn long_lines_are_cut_on_a_char_boundary() {
        let dir = tempfile::tempdir().unwrap();
        let line = format!("{}needle", "é".repeat(400));
        fs::write(dir.path().join("l.txt"), &line).unwrap();
        let index = FileIndex::scan(dir.path(), false);
        let r = search(&index, &Needle::new("needle").unwrap(), None);
        assert_eq!(r.hits.len(), 1);
        assert!(r.hits[0].text.len() <= MAX_TEXT_BYTES);
        assert_eq!(r.hits[0].match_start, None);
    }

    #[test]
    fn search_cancellable_stops_when_cancelled() {
        use std::sync::atomic::{AtomicBool, Ordering};

        let (_d, index) = project();
        let needle = Needle::new("foo").unwrap();
        let cancelled = AtomicBool::new(true);
        assert!(
            search_cancellable(&index, &needle, None, || cancelled.load(Ordering::Relaxed))
                .is_none()
        );
        cancelled.store(false, Ordering::Relaxed);
        let results =
            search_cancellable(&index, &needle, None, || cancelled.load(Ordering::Relaxed))
                .unwrap();
        assert_eq!(results.hits.len(), 2);
    }

    #[test]
    fn ascii_ignore_case_preserves_utf8_byte_offsets() {
        let needle = Needle::new("foo_bar").unwrap();
        let line = "café FOO_Bar baz";
        assert_eq!(needle.find(line), Some("café ".len()));
        assert_eq!(needle.find("short"), None);
        let punct = Needle::new("::run").unwrap();
        assert_eq!(punct.find("mod::RUN()"), Some(3));
    }

    #[test]
    fn search_cancellable_exits_early_between_files() {
        let (_d, index) = project();
        let needle = Needle::new("foo").unwrap();
        let calls = std::cell::Cell::new(0usize);
        let res = search_cancellable(&index, &needle, None, || {
            let n = calls.get();
            calls.set(n + 1);
            n >= 1
        });
        assert!(res.is_none());
        assert_eq!(calls.get(), 2);
    }
}
