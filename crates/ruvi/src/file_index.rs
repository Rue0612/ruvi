//! Shared file-index engine (T3.3).
//!
//! The file picker and the file tree are separate UIs that share this engine:
//! one place that knows which files belong to a project (ignore rules, hidden
//! files) and how to rank them against a typed query. Nothing here touches the
//! disk until [`FileIndex::scan`] is called, so it costs nothing at startup.

use std::path::{Path, PathBuf};

use ignore::WalkBuilder;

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

/// Score for a matched char right after the previous matched char.
const CONSECUTIVE: i32 = 6;
/// Bonus for a match at the start of the path or of a path component.
const COMPONENT_START: i32 = 9;
/// Bonus for a match after `_`, `-`, `.` or a space, or at a camelCase hump.
const WORD_START: i32 = 6;
/// Extra bonus for matches inside the file name (after the last `/`).
const IN_NAME: i32 = 2;
/// Every matched char scores this much, so longer matches beat nothing.
const BASE: i32 = 1;
const NEG: i32 = i32::MIN / 2;

/// Ranks [`FileIndex`] files against a query.
///
/// A small in-house fuzzy matcher (no dependency): every space-separated term
/// of the query must appear in the path as a subsequence, and the best
/// alignment is scored by consecutive runs, word and path-component starts,
/// matches in the file name, and the gaps between matches. Smart case: an
/// uppercase letter in the query makes the search case-sensitive.
#[derive(Debug, Default)]
pub struct Ranker {
    hay: Vec<char>,
    folded: Vec<char>,
    bonus: Vec<i32>,
    score: Vec<i32>,
    from: Vec<u32>,
    prev_row: Vec<i32>,
    cur_row: Vec<i32>,
}

fn fold(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

impl Ranker {
    /// Creates a ranker.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Indices into `index` of the files matching `query`, best first. An empty
    /// query keeps every file in path order. Ties go to the shorter path, then
    /// to path order.
    pub fn rank(&mut self, index: &FileIndex, query: &str) -> Vec<usize> {
        let terms = Terms::parse(query);
        if terms.list.is_empty() {
            return (0..index.len()).collect();
        }
        let mut scored: Vec<(i32, usize)> = Vec::new();
        for (idx, file) in index.files.iter().enumerate() {
            if let Some((score, _)) = self.match_file(file, &terms, false) {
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

    /// Score of `text` against `query` (higher is better), or `None` when
    /// `query` does not match. An empty query matches everything with `0`.
    pub fn score(&mut self, text: &str, query: &str) -> Option<i32> {
        let terms = Terms::parse(query);
        if terms.list.is_empty() {
            return Some(0);
        }
        self.match_file(text, &terms, false).map(|(score, _)| score)
    }

    /// Char positions of `file` that `query` matched, for highlighting.
    pub fn match_positions(&mut self, file: &str, query: &str) -> Vec<usize> {
        let terms = Terms::parse(query);
        if terms.list.is_empty() {
            return Vec::new();
        }
        let mut out = self
            .match_file(file, &terms, true)
            .map(|(_, positions)| positions)
            .unwrap_or_default();
        out.sort_unstable();
        out.dedup();
        out
    }

    fn match_file(
        &mut self,
        file: &str,
        terms: &Terms,
        want_positions: bool,
    ) -> Option<(i32, Vec<usize>)> {
        self.hay.clear();
        self.hay.extend(file.chars());
        self.folded.clear();
        self.folded.extend(self.hay.iter().map(|&c| fold(c)));
        // Cheap reject before any scoring: each term must be a subsequence.
        for term in &terms.list {
            if !is_subsequence(term, &self.hay, &self.folded, terms.case_sensitive) {
                return None;
            }
        }
        self.bonus.clear();
        let name_start = self
            .hay
            .iter()
            .rposition(|&c| c == '/')
            .map_or(0, |i| i + 1);
        for (j, &c) in self.hay.iter().enumerate() {
            let prev = j.checked_sub(1).map(|p| self.hay[p]);
            let mut b = BASE;
            b += match prev {
                None | Some('/') => COMPONENT_START,
                Some('_' | '-' | '.' | ' ') => WORD_START,
                Some(p) if p.is_lowercase() && c.is_uppercase() => WORD_START,
                _ => 0,
            };
            if j >= name_start {
                b += IN_NAME;
            }
            self.bonus.push(b);
        }
        let mut total = 0;
        let mut positions = Vec::new();
        for term in &terms.list {
            let (score, found) = self.align(term, terms.case_sensitive, want_positions)?;
            total += score;
            positions.extend(found);
        }
        Some((total, positions))
    }

    /// Best-scoring alignment of one term against the current haystack.
    #[expect(
        clippy::cast_possible_truncation,
        reason = "positions index a short file name"
    )]
    fn align(
        &mut self,
        term: &[char],
        case_sensitive: bool,
        want_positions: bool,
    ) -> Option<(i32, Vec<usize>)> {
        let (n, m) = (term.len(), self.hay.len());
        let cols = m;
        let keep_rows = if want_positions { n } else { 1 };
        self.score.clear();
        self.score.resize(keep_rows * cols, NEG);
        self.from.clear();
        self.from.resize(keep_rows * cols, u32::MAX);
        let row_of = |i: usize| if want_positions { i } else { 0 };
        // `prev` holds the row of the previous term char when not keeping all rows.
        let mut prev_row = std::mem::take(&mut self.prev_row);
        let mut cur_row = std::mem::take(&mut self.cur_row);
        prev_row.clear();
        prev_row.resize(m, NEG);
        for (i, &tc) in term.iter().enumerate() {
            cur_row.clear();
            cur_row.resize(m, NEG);
            // Best `prev[k] - gap` over k <= j-2, with its argmax.
            let mut gap_best = NEG;
            let mut gap_idx = u32::MAX;
            for j in 0..m {
                if j >= 2 && prev_row[j - 2] > NEG {
                    if gap_best > NEG {
                        gap_best -= 1;
                    }
                    if prev_row[j - 2] >= gap_best {
                        gap_best = prev_row[j - 2];
                        gap_idx = (j - 2) as u32;
                    }
                } else if gap_best > NEG {
                    gap_best -= 1;
                }
                let hc = if case_sensitive {
                    self.hay[j]
                } else {
                    self.folded[j]
                };
                if hc != tc {
                    continue;
                }
                let (base, pred) = if i == 0 {
                    (0, u32::MAX)
                } else {
                    let mut best = (NEG, u32::MAX);
                    if j >= 1 && prev_row[j - 1] > NEG {
                        best = (prev_row[j - 1] + CONSECUTIVE, (j - 1) as u32);
                    }
                    if gap_best > best.0 {
                        best = (gap_best, gap_idx);
                    }
                    if best.0 <= NEG {
                        continue;
                    }
                    best
                };
                let value = base + self.bonus[j];
                cur_row[j] = value;
                if want_positions {
                    self.score[row_of(i) * cols + j] = value;
                    self.from[row_of(i) * cols + j] = pred;
                }
            }
            std::mem::swap(&mut prev_row, &mut cur_row);
        }
        let best = prev_row
            .iter()
            .enumerate()
            .filter(|&(_, &s)| s > NEG)
            .max_by_key(|&(j, &s)| (s, std::cmp::Reverse(j)))
            .map(|(j, &s)| (j, s));
        self.prev_row = prev_row;
        self.cur_row = cur_row;
        let (best_j, best) = best?;
        let mut positions = Vec::new();
        if want_positions {
            let mut j = best_j;
            for i in (0..n).rev() {
                positions.push(j);
                if i > 0 {
                    j = self.from[i * cols + j] as usize;
                }
            }
        }
        Some((best, positions))
    }
}

/// The query split into space-separated terms, folded unless smart case says
/// the search is case-sensitive.
struct Terms {
    list: Vec<Vec<char>>,
    case_sensitive: bool,
}

impl Terms {
    fn parse(query: &str) -> Self {
        let case_sensitive = query.chars().any(char::is_uppercase);
        let list = query
            .split_whitespace()
            .map(|t| {
                t.chars()
                    .map(|c| if case_sensitive { c } else { fold(c) })
                    .collect()
            })
            .collect();
        Self {
            list,
            case_sensitive,
        }
    }
}

fn is_subsequence(term: &[char], hay: &[char], folded: &[char], case_sensitive: bool) -> bool {
    let hay = if case_sensitive { hay } else { folded };
    let mut it = hay.iter();
    term.iter().all(|t| it.any(|h| h == t))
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
        assert_eq!(ranker.rank(&index, "zzzz"), [] as [usize; 0]);
    }

    #[test]
    fn smart_case_and_match_positions() {
        let dir = project();
        let index = FileIndex::scan(dir.path(), false);
        let mut ranker = Ranker::new();
        assert_eq!(names(&index, &ranker.rank(&index, "readme")), ["README.md"]);
        assert_eq!(ranker.rank(&index, "Main"), [] as [usize; 0]);
        assert_eq!(ranker.match_positions("src/main.rs", "main"), [4, 5, 6, 7]);
        assert_eq!(ranker.match_positions("src/main.rs", "sm"), [0, 4]);
        assert_eq!(
            ranker.match_positions("src/main.rs", "rs main"),
            [4, 5, 6, 7, 9, 10]
        );
        assert_eq!(ranker.match_positions("src/main.rs", ""), [] as [usize; 0]);
    }

    #[test]
    fn name_and_word_starts_beat_scattered_matches() {
        let dir = tempfile::tempdir().unwrap();
        for rel in [
            "src/domain.rs",
            "src/main.rs",
            "mainframe/notes.txt",
            "a/b/my_app_main.rs",
        ] {
            let p = dir.path().join(rel);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, "").unwrap();
        }
        let index = FileIndex::scan(dir.path(), false);
        let mut ranker = Ranker::new();
        let hits = names(&index, &ranker.rank(&index, "main"));
        assert_eq!(hits[0], "src/main.rs", "{hits:?}");
        assert_eq!(hits.last().map(String::as_str), Some("src/domain.rs"));
        let hits = names(&index, &ranker.rank(&index, "sm"));
        assert_eq!(hits[0], "src/main.rs", "{hits:?}");
    }

    #[test]
    fn unicode_and_every_term_must_match() {
        let dir = tempfile::tempdir().unwrap();
        for rel in ["ação/ÉPICO.md", "ação/notas.md"] {
            let p = dir.path().join(rel);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, "").unwrap();
        }
        let index = FileIndex::scan(dir.path(), false);
        let mut ranker = Ranker::new();
        assert_eq!(
            names(&index, &ranker.rank(&index, "épico")),
            ["ação/ÉPICO.md"]
        );
        assert_eq!(names(&index, &ranker.rank(&index, "ação md")).len(), 2);
        assert_eq!(ranker.rank(&index, "ação zzz"), [] as [usize; 0]);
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
