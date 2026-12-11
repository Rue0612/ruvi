//! Shared file-index engine (T3.3).
//!
//! The file picker and the file tree are separate UIs that share this engine:
//! one place that knows which files belong to a project (ignore rules, hidden
//! files) and how to rank them against a typed query. Nothing here touches the
//! disk until [`FileIndex::scan`] is called, so it costs nothing at startup.

use std::path::{Path, PathBuf};

use ignore::WalkBuilder;
use nucleo_matcher::pattern::{CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};

/// Most files an index keeps; a scan of a bigger tree is cut here.
pub const MAX_FILES: usize = 100_000;

/// Walker that lists a project the way every file UI should: honors
/// `.gitignore`, `.ignore` and global git excludes, never follows symlinks,
/// and skips dotfiles unless `show_hidden` is set.
#[must_use]
pub fn walker(root: &Path, show_hidden: bool) -> WalkBuilder {
    let mut builder = WalkBuilder::new(root);
    builder
        .hidden(!show_hidden)
        .follow_links(false)
        // Honor `.gitignore` even when `root` is not inside a git repository.
        .require_git(false)
        // `.git` is never useful to browse, even with hidden files shown.
        .filter_entry(|entry| entry.file_name() != ".git");
    builder
}

/// The files of a project, as paths relative to its root.
#[derive(Clone, Debug, Default)]
pub struct FileIndex {
    root: PathBuf,
    files: Vec<String>,
    truncated: bool,
}

impl FileIndex {
    /// Walks `root` and collects its files (not directories), sorted by path.
    #[must_use]
    pub fn scan(root: &Path, show_hidden: bool) -> Self {
        let mut files = Vec::new();
        let mut truncated = false;
        for entry in walker(root, show_hidden).build().flatten() {
            if !entry.file_type().is_some_and(|t| t.is_file()) {
                continue;
            }
            if files.len() >= MAX_FILES {
                truncated = true;
                break;
            }
            if let Ok(rel) = entry.path().strip_prefix(root) {
                // Non-UTF-8 names are shown lossily and cannot be opened by name;
                // keep them out instead of opening the wrong file.
                if let Some(rel) = rel.to_str() {
                    files.push(rel.to_owned());
                }
            }
        }
        files.sort_unstable();
        Self {
            root: root.to_path_buf(),
            files,
            truncated,
        }
    }

    /// The directory the index was scanned from.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Number of indexed files.
    #[must_use]
    pub fn len(&self) -> usize {
        self.files.len()
    }

    /// `true` when no file was found.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// `true` when the tree had more than [`MAX_FILES`] files.
    #[must_use]
    pub const fn is_truncated(&self) -> bool {
        self.truncated
    }

    /// The file at `idx`, relative to the root.
    #[must_use]
    pub fn file(&self, idx: usize) -> Option<&str> {
        self.files.get(idx).map(String::as_str)
    }

    /// Absolute path of the file at `idx`.
    #[must_use]
    pub fn path(&self, idx: usize) -> Option<PathBuf> {
        self.file(idx).map(|rel| self.root.join(rel))
    }
}

/// Ranks [`FileIndex`] files against a query with the `nucleo` matcher.
pub struct Ranker {
    matcher: Matcher,
    buf: Vec<char>,
}

impl Default for Ranker {
    fn default() -> Self {
        Self::new()
    }
}

impl Ranker {
    /// Creates a ranker tuned for file paths.
    #[must_use]
    pub fn new() -> Self {
        Self {
            matcher: Matcher::new(Config::DEFAULT.match_paths()),
            buf: Vec::new(),
        }
    }

    /// Indices into `index` of the files matching `query`, best first. An empty
    /// query keeps every file in path order. Ties go to the shorter path, then
    /// to path order. Smart case: an uppercase letter makes the query exact.
    pub fn rank(&mut self, index: &FileIndex, query: &str) -> Vec<usize> {
        if query.trim().is_empty() {
            return (0..index.len()).collect();
        }
        let pattern = Pattern::parse(query, CaseMatching::Smart, Normalization::Smart);
        let mut scored: Vec<(u32, usize)> = Vec::new();
        for (idx, file) in index.files.iter().enumerate() {
            let hay = Utf32Str::new(file, &mut self.buf);
            if let Some(score) = pattern.score(hay, &mut self.matcher) {
                scored.push((score, idx));
            }
        }
        scored.sort_unstable_by(|(sa, ia), (sb, ib)| {
            sb.cmp(sa)
                .then_with(|| index.files[*ia].len().cmp(&index.files[*ib].len()))
                .then_with(|| ia.cmp(ib))
        });
        scored.into_iter().map(|(_, idx)| idx).collect()
    }

    /// Char positions of `file` that `query` matched, for highlighting.
    pub fn match_positions(&mut self, file: &str, query: &str) -> Vec<usize> {
        if query.trim().is_empty() {
            return Vec::new();
        }
        let pattern = Pattern::parse(query, CaseMatching::Smart, Normalization::Smart);
        let hay = Utf32Str::new(file, &mut self.buf);
        let mut out = Vec::new();
        if pattern.indices(hay, &mut self.matcher, &mut out).is_none() {
            return Vec::new();
        }
        out.sort_unstable();
        out.dedup();
        out.into_iter().map(|i| i as usize).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn project() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for (rel, body) in [
            ("src/main.rs", ""),
            ("src/lib.rs", ""),
            ("src/deep/mod.rs", ""),
            ("README.md", ""),
            (".hidden", ""),
            (".git/config", ""),
            ("target/out.o", ""),
            (".gitignore", "target/\n"),
        ] {
            let p = root.join(rel);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, body).unwrap();
        }
        dir
    }

    fn names(index: &FileIndex, hits: &[usize]) -> Vec<String> {
        hits.iter()
            .map(|&i| index.file(i).unwrap().to_owned())
            .collect()
    }

    #[test]
    fn scan_honors_gitignore_and_hides_dotfiles() {
        let dir = project();
        let index = FileIndex::scan(dir.path(), false);
        let all = names(&index, &(0..index.len()).collect::<Vec<_>>());
        assert_eq!(
            all,
            ["README.md", "src/deep/mod.rs", "src/lib.rs", "src/main.rs"]
        );
        assert!(!index.is_truncated());
    }

    #[test]
    fn scan_can_show_hidden_but_never_git_dir() {
        let dir = project();
        let index = FileIndex::scan(dir.path(), true);
        let all = names(&index, &(0..index.len()).collect::<Vec<_>>());
        assert!(all.contains(&".hidden".to_owned()));
        assert!(all.contains(&".gitignore".to_owned()));
        assert!(!all.iter().any(|f| f.starts_with(".git/")));
        assert!(!all.iter().any(|f| f.starts_with("target/")));
    }

    #[test]
    fn empty_query_keeps_path_order_and_query_ranks_best_first() {
        let dir = project();
        let index = FileIndex::scan(dir.path(), false);
        let mut ranker = Ranker::new();
        assert_eq!(ranker.rank(&index, "").len(), 4);
        let hits = names(&index, &ranker.rank(&index, "main"));
        assert_eq!(hits.first().map(String::as_str), Some("src/main.rs"));
        let hits = names(&index, &ranker.rank(&index, "mod"));
        assert_eq!(hits, ["src/deep/mod.rs"]);
        assert!(ranker.rank(&index, "zzzz").is_empty());
    }

    #[test]
    fn smart_case_and_match_positions() {
        let dir = project();
        let index = FileIndex::scan(dir.path(), false);
        let mut ranker = Ranker::new();
        assert_eq!(names(&index, &ranker.rank(&index, "readme")), ["README.md"]);
        assert!(ranker.rank(&index, "Main").is_empty());
        assert_eq!(ranker.match_positions("src/main.rs", "main"), [4, 5, 6, 7]);
        assert!(ranker.match_positions("src/main.rs", "").is_empty());
    }

    #[test]
    fn path_resolves_against_root() {
        let dir = project();
        let index = FileIndex::scan(dir.path(), false);
        let idx = (0..index.len())
            .find(|&i| index.file(i) == Some("src/lib.rs"))
            .unwrap();
        assert_eq!(index.path(idx), Some(dir.path().join("src/lib.rs")));
    }
}
