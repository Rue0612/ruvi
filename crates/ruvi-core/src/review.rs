//! Frontend-agnostic multi-file code review engine.

use std::path::{Path, PathBuf};

use thiserror::Error;

use crate::diff::{DiffHunk, DiffRowKind, align_diff_rows, compute_hunks};
use crate::editor::BufferId;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ReviewLayout {
    #[default]
    SideBySide,
    Inline,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum HunkDecision {
    #[default]
    Pending,
    Accepted,
    Rejected,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ReviewDecision {
    Accepted,
    Partial,
    Rejected,
}
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum ReviewError {
    #[error("review has no file matching `{0}`")]
    UnknownFile(String),
    #[error("hunk index {hunk} out of range (file has {count} hunks)")]
    InvalidHunk { hunk: usize, count: usize },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ReviewHunk {
    pub diff: DiffHunk,
    pub decision: HunkDecision,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReviewFile {
    pub path: PathBuf,
    pub buffer: Option<BufferId>,
    pub base_version: Option<u64>,
    pub before_lines: Vec<String>,
    pub after_lines: Vec<String>,
    pub hunks: Vec<ReviewHunk>,
    trailing_nl: (bool, bool),
}

impl ReviewFile {
    #[must_use]
    pub fn from_texts(
        path: PathBuf,
        buffer: Option<BufferId>,
        base_version: Option<u64>,
        before: &str,
        after: &str,
    ) -> Self {
        let decision = HunkDecision::Pending;
        Self {
            path,
            buffer,
            base_version,
            before_lines: before.lines().map(str::to_owned).collect(),
            after_lines: after.lines().map(str::to_owned).collect(),
            hunks: compute_hunks(before, after)
                .into_iter()
                .map(|diff| ReviewHunk { diff, decision })
                .collect(),
            trailing_nl: (before.ends_with('\n'), after.ends_with('\n')),
        }
    }
    #[must_use]
    pub fn hunk_counts(&self) -> (usize, usize, usize) {
        let c = |d| self.hunks.iter().filter(|h| h.decision == d).count();
        let (a, r) = (c(HunkDecision::Accepted), c(HunkDecision::Rejected));
        (a, r, self.hunks.len() - a - r)
    }
    /// Applies ONLY [`HunkDecision::Accepted`] hunks to `before_lines`.
    #[must_use]
    pub fn reconstruct_final_text(&self) -> String {
        let (b, a, mut oi, mut out) = (&self.before_lines, &self.after_lines, 0, Vec::new());
        for h in &self.hunks {
            let d = h.diff;
            let (os, oe) = (
                d.old_start.min(b.len()),
                (d.old_start + d.old_count).min(b.len()),
            );
            let (ns, ne) = (
                d.new_start.min(a.len()),
                (d.new_start + d.new_count).min(a.len()),
            );
            out.extend(b[oi..os].iter().map(String::as_str));
            let src = if h.decision == HunkDecision::Accepted {
                &a[ns..ne]
            } else {
                &b[os..oe]
            };
            out.extend(src.iter().map(String::as_str));
            oi = oe;
        }
        out.extend(b[oi..].iter().map(String::as_str));
        if out.is_empty() {
            return String::new();
        }
        let mut text = out.join("\n");
        let eof = self.hunks.last().is_some_and(|h| {
            h.decision == HunkDecision::Accepted && h.diff.old_start + h.diff.old_count == b.len()
        });
        if [self.trailing_nl.0, self.trailing_nl.1][usize::from(eof)] {
            text.push('\n');
        }
        text
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReviewFileSummary {
    pub path: PathBuf,
    pub counts: (usize, usize, usize),
    pub active: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RowHunkInfo {
    pub index: usize,
    pub decision: HunkDecision,
    pub is_header: bool,
    pub is_active: bool,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReviewRow {
    pub left: Option<(usize, String)>,
    pub right: Option<(usize, String)>,
    pub kind: DiffRowKind,
    pub hunk: Option<RowHunkInfo>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReviewSnapshot {
    pub id: u64,
    pub title: String,
    pub layout: ReviewLayout,
    pub files: Vec<ReviewFileSummary>,
    pub active_file: usize,
    pub active_hunk: usize,
    pub scroll_row: usize,
    pub note: Option<String>,
    pub rows: Vec<ReviewRow>,
    /// Visual row ranges `(start_row, end_row)` indexed by 0-based hunk index.
    pub hunk_spans: Vec<(usize, usize)>,
}
impl ReviewSnapshot {
    #[must_use]
    pub fn hunk_at_row(&self, row: usize) -> Option<usize> {
        self.rows.get(row).and_then(|r| r.hunk.map(|h| h.index))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReviewSession {
    pub id: u64,
    pub plugin: String,
    pub title: String,
    pub description: Option<String>,
    pub layout: ReviewLayout,
    pub files: Vec<ReviewFile>,
    pub active_file: usize,
    pub active_hunk: usize,
    pub scroll_row: usize,
    pub note: Option<String>,
}

impl ReviewSession {
    pub fn next_hunk(&mut self) -> bool {
        let count = self
            .files
            .get(self.active_file)
            .map_or(0, |x| x.hunks.len());
        if self.active_hunk + 1 < count {
            return self.jump(self.active_file, self.active_hunk + 1);
        }
        ((self.active_file + 1)..self.files.len())
            .find(|&i| !self.files[i].hunks.is_empty())
            .is_some_and(|i| self.jump(i, 0))
    }
    pub fn prev_hunk(&mut self) -> bool {
        if self.active_hunk > 0 {
            return self.jump(self.active_file, self.active_hunk - 1);
        }
        let prev = (0..self.active_file)
            .rev()
            .find(|&i| !self.files[i].hunks.is_empty());
        prev.is_some_and(|i| self.jump(i, self.files[i].hunks.len() - 1))
    }
    pub fn next_file(&mut self) -> bool {
        self.active_file + 1 < self.files.len() && self.jump(self.active_file + 1, 0)
    }
    pub fn prev_file(&mut self) -> bool {
        self.active_file > 0 && self.jump(self.active_file - 1, 0)
    }
    pub fn accept_hunk(&mut self) -> bool {
        self.set_hunk(HunkDecision::Accepted)
    }
    pub fn reject_hunk(&mut self) -> bool {
        self.set_hunk(HunkDecision::Rejected)
    }
    pub fn accept_file(&mut self) {
        self.set_file(HunkDecision::Accepted);
    }
    pub fn reject_file(&mut self) {
        self.set_file(HunkDecision::Rejected);
    }
    /// Toggles `SideBySide` <-> `Inline` (`v`), mutating ONLY `self.layout`.
    pub const fn toggle_layout(&mut self) -> ReviewLayout {
        self.layout = match self.layout {
            ReviewLayout::SideBySide => ReviewLayout::Inline,
            ReviewLayout::Inline => ReviewLayout::SideBySide,
        };
        self.layout
    }
    pub fn focus(
        &mut self,
        file: Option<&str>,
        hunk: Option<usize>,
        layout: Option<ReviewLayout>,
        note: Option<Option<String>>,
    ) -> Result<(), ReviewError> {
        let tf = match file {
            Some(q) => {
                let f = |x: &ReviewFile| x.path == Path::new(q) || x.path.ends_with(q);
                self.files
                    .iter()
                    .position(f)
                    .ok_or_else(|| ReviewError::UnknownFile(q.into()))?
            }
            None => self.active_file,
        };
        let count = self.files.get(tf).map_or(0, |f| f.hunks.len());
        let th = match hunk {
            Some(h) if h < count || (h == 0 && count == 0) => h,
            Some(h) => return Err(ReviewError::InvalidHunk { hunk: h, count }),
            None if tf != self.active_file => 0,
            None => self.active_hunk.min(count.saturating_sub(1)),
        };
        if let Some(l) = layout {
            self.layout = l;
        }
        if let Some(n) = note {
            self.note = n.filter(|s| !s.is_empty());
        }
        if tf != self.active_file || th != self.active_hunk || hunk.is_some() {
            self.jump(tf, th);
        }
        Ok(())
    }
    #[must_use]
    pub fn reconstruct_final_text(&self, idx: usize) -> Option<String> {
        self.files.get(idx).map(ReviewFile::reconstruct_final_text)
    }
    #[must_use]
    pub fn all_decided(&self) -> bool {
        self.files
            .iter()
            .flat_map(|f| &f.hunks)
            .all(|h| h.decision != HunkDecision::Pending)
    }
    #[must_use]
    pub fn summary_decision(&self) -> ReviewDecision {
        let (mut t, mut a) = (0usize, 0usize);
        for h in self.files.iter().flat_map(|f| &f.hunks) {
            (t, a) = (t + 1, a + usize::from(h.decision == HunkDecision::Accepted));
        }
        match (a == t, a == 0) {
            (true, _) => ReviewDecision::Accepted,
            (_, true) => ReviewDecision::Rejected,
            _ => ReviewDecision::Partial,
        }
    }
    #[must_use]
    pub fn snapshot(&self) -> ReviewSnapshot {
        let f = self.files.get(self.active_file);
        let rows = f.map_or_else(Vec::new, |x| self.rows_for(x, self.active_hunk));
        let mut hunk_spans = vec![(0, 0); f.map_or(0, |x| x.hunks.len())];
        for (idx, row) in rows.iter().enumerate() {
            if let Some(h) = row.hunk {
                let s = &mut hunk_spans[h.index];
                (s.0, s.1) = (if s.1 == 0 { idx } else { s.0 }, idx + 1);
            }
        }
        let scroll_row = self.scroll_row.min(rows.len().saturating_sub(1));
        ReviewSnapshot {
            id: self.id,
            title: self.title.clone(),
            layout: self.layout,
            files: self
                .files
                .iter()
                .enumerate()
                .map(|(i, x)| ReviewFileSummary {
                    path: x.path.clone(),
                    counts: x.hunk_counts(),
                    active: i == self.active_file,
                })
                .collect(),
            active_file: self.active_file,
            active_hunk: self.active_hunk,
            scroll_row,
            note: self.note.clone(),
            rows,
            hunk_spans,
        }
    }
    fn rows_for(&self, f: &ReviewFile, hunk: usize) -> Vec<ReviewRow> {
        match self.layout {
            ReviewLayout::SideBySide => build_side_by_side(f, hunk),
            ReviewLayout::Inline => build_inline(f, hunk),
        }
    }
    fn jump(&mut self, file: usize, hunk: usize) -> bool {
        (self.active_file, self.active_hunk, self.scroll_row) = (file, hunk, 0);
        if let Some(f) = self.files.get(file) {
            let rows = self.rows_for(f, hunk);
            self.scroll_row = rows
                .iter()
                .position(|r| r.hunk.is_some_and(|h| h.index == hunk))
                .unwrap_or(0);
        }
        true
    }
    fn set_hunk(&mut self, d: HunkDecision) -> bool {
        self.files
            .get_mut(self.active_file)
            .and_then(|f| f.hunks.get_mut(self.active_hunk))
            .is_some_and(|h| {
                h.decision = d;
                true
            })
    }
    fn set_file(&mut self, d: HunkDecision) {
        if let Some(f) = self.files.get_mut(self.active_file) {
            f.hunks.iter_mut().for_each(|h| h.decision = d);
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct ReviewStore {
    next_id: u64,
    sessions: Vec<ReviewSession>,
    active: Option<u64>,
}

impl ReviewStore {
    pub fn insert(&mut self, mut session: ReviewSession) -> u64 {
        self.next_id = self.next_id.saturating_add(1);
        session.id = self.next_id;
        self.sessions.push(session);
        self.active = Some(self.next_id);
        self.next_id
    }
    #[must_use]
    pub fn active(&self) -> Option<&ReviewSession> {
        let id = self.active?;
        self.sessions.iter().find(|s| s.id == id)
    }
    pub fn active_mut(&mut self) -> Option<&mut ReviewSession> {
        self.get_mut(self.active?)
    }
    pub fn get_mut(&mut self, id: u64) -> Option<&mut ReviewSession> {
        self.sessions.iter_mut().find(|s| s.id == id)
    }
    pub fn set_active(&mut self, id: u64) -> bool {
        if self.sessions.iter().any(|s| s.id == id) {
            self.active = Some(id);
            return true;
        }
        false
    }
    pub fn remove(&mut self, id: u64) -> Option<ReviewSession> {
        let pos = self.sessions.iter().position(|s| s.id == id)?;
        let r = self.sessions.remove(pos);
        if self.active == Some(id) {
            self.active = self.sessions.last().map(|s| s.id);
        }
        Some(r)
    }
    pub fn remove_plugin(&mut self, plugin: &str) -> Vec<ReviewSession> {
        let (rm, kept) = self.sessions.drain(..).partition(|s| s.plugin == plugin);
        self.sessions = kept;
        if self
            .active
            .is_some_and(|id| self.sessions.iter().all(|s| s.id != id))
        {
            self.active = self.sessions.last().map(|s| s.id);
        }
        rm
    }
    #[must_use]
    pub fn sessions(&self) -> &[ReviewSession] {
        &self.sessions
    }
}

fn build_side_by_side(file: &ReviewFile, active: usize) -> Vec<ReviewRow> {
    let (b, a) = (&file.before_lines, &file.after_lines);
    let diffs: Vec<DiffHunk> = file.hunks.iter().map(|h| h.diff).collect();
    let (mut rows, mut cur) = (Vec::<ReviewRow>::new(), 0usize);
    for row in align_diff_rows(b.len(), a.len(), &diffs) {
        let (l, r) = (row.left_row.map(|x| x.0), row.right_row.map(|x| x.0));
        let in_h = |d: DiffHunk| {
            l.is_some_and(|x| x < d.old_start + d.old_count)
                || r.is_some_and(|x| x < d.new_start + d.new_count)
        };
        let mut hunk = None;
        if row.kind != DiffRowKind::Equal {
            while cur < file.hunks.len() && !in_h(file.hunks[cur].diff) {
                cur += 1;
            }
            if let Some(h) = file.hunks.get(cur) {
                let last = rows.last().and_then(|x| x.hunk);
                hunk = Some(RowHunkInfo {
                    index: cur,
                    decision: h.decision,
                    is_header: last.is_none_or(|x| x.index != cur),
                    is_active: cur == active,
                });
            }
        }
        let (left, right) = (
            l.map(|x| (x + 1, b[x].clone())),
            r.map(|x| (x + 1, a[x].clone())),
        );
        rows.push(ReviewRow {
            left,
            right,
            kind: row.kind,
            hunk,
        });
    }
    rows
}

fn build_inline(file: &ReviewFile, active: usize) -> Vec<ReviewRow> {
    use DiffRowKind::{Added, Deleted, Equal};
    let (before, after) = (&file.before_lines, &file.after_lines);
    let (mut rows, mut oi, mut ni) = (Vec::new(), 0, 0);
    let mut push = |left, right, kind, hunk| {
        rows.push(ReviewRow {
            left,
            right,
            kind,
            hunk,
        });
    };
    for idx in 0..=file.hunks.len() {
        let fallback = (before.len(), after.len());
        let (ol, nl) = file
            .hunks
            .get(idx)
            .map_or(fallback, |h| (h.diff.old_start, h.diff.new_start));
        while oi < ol && ni < nl {
            let l = Some((oi + 1, before[oi].clone()));
            push(l, Some((ni + 1, String::new())), Equal, None);
            (oi, ni) = (oi + 1, ni + 1);
        }
        let Some(hunk) = file.hunks.get(idx) else {
            break;
        };
        let (diff, decision, is_active) = (hunk.diff, hunk.decision, idx == active);
        let mk = |is_header| {
            Some(RowHunkInfo {
                index: idx,
                decision,
                is_header,
                is_active,
            })
        };
        let (old_end, new_end) = (
            diff.old_start + diff.old_count,
            diff.new_start + diff.new_count,
        );
        for (off, line) in before[diff.old_start..old_end].iter().enumerate() {
            let left = Some((diff.old_start + off + 1, line.clone()));
            push(left, None, Deleted, mk(off == 0));
        }
        for (off, line) in after[diff.new_start..new_end].iter().enumerate() {
            let right = Some((diff.new_start + off + 1, line.clone()));
            push(None, right, Added, mk(diff.old_count == 0 && off == 0));
        }
        (oi, ni) = (old_end, new_end);
    }
    rows
}

#[cfg(test)]
#[path = "review_tests.rs"]
mod tests;
