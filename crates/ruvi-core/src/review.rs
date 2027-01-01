//! Frontend-agnostic multi-file code review engine.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use thiserror::Error;

use crate::diff::{DiffHunk, compute_hunks};
use crate::disk_base::DiskBase;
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
    /// What the file held on disk when it was proposed. `None` when the end
    /// of the review doesn't write it: the text has no file, or one outside
    /// the folders the plugin may reach.
    pub disk: Option<DiskBase>,
    pub before_lines: Vec<String>,
    pub after_lines: Vec<String>,
    pub hunks: Vec<ReviewHunk>,
    /// Why the user rejected hunks, by the hunk's base lines
    /// `(first, count)` (decision 0031).
    pub reasons: BTreeMap<(usize, usize), String>,
    /// How many times the user changed the proposed text.
    pub(crate) edits: u64,
    /// The proposal as the plugin sent it, without the user's edits.
    proposed: String,
    trailing_nl: (bool, bool),
    /// Set when the change deletes the file (decision 0029).
    pub deletion: Option<Deletion>,
    /// Whether it starts from a text of a pull request, not from the user's
    /// file, which then never gets it (decision 0122).
    pub given_base: bool,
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
        let mut file = Self {
            path,
            buffer,
            base_version,
            disk: None,
            before_lines: before.lines().map(str::to_owned).collect(),
            after_lines: after.lines().map(str::to_owned).collect(),
            hunks: compute_hunks(before, after)
                .into_iter()
                .map(|diff| ReviewHunk { diff, decision })
                .collect(),
            reasons: BTreeMap::new(),
            edits: 0,
            proposed: String::new(),
            trailing_nl: (before.ends_with('\n'), after.ends_with('\n')),
            deletion: None,
            given_base: false,
        };
        file.proposed = file.after_text();
        file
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
    /// Whether the change deletes the file.
    pub deletes: bool,
    pub active: bool,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReviewSnapshot {
    pub id: u64,
    pub title: String,
    pub layout: ReviewLayout,
    pub files: Vec<ReviewFileSummary>,
    pub active_file: usize,
    pub active_hunk: usize,
    /// The decision on the active hunk; `None` when its file has no hunk.
    pub active_decision: Option<HunkDecision>,
    /// Whether `layout` is the recommended view, not one the user picked.
    pub recommended: bool,
    /// Why the user rejected the active hunk, when they did.
    pub active_reason: Option<String>,
    pub note: Option<String>,
    /// What each text is called, when the review is a list of texts.
    pub list: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReviewSession {
    pub id: u64,
    pub plugin: String,
    pub title: String,
    pub description: Option<String>,
    /// The project's folder, without symbolic links.
    pub root: PathBuf,
    pub layout: ReviewLayout,
    pub files: Vec<ReviewFile>,
    pub active_file: usize,
    pub active_hunk: usize,
    pub note: Option<String>,
    /// Set when the review is a list of texts to keep or leave out and not
    /// a change: what one of them is called, such as `note`. The lines of
    /// the base are their headings, and each hunk is the text under one.
    pub list: Option<String>,
    /// Grows each time the plugin updates the review or its text changes, so that a question
    /// about what it was is not taken for an answer about what it is.
    pub revision: u64,
    /// Whether it is only read, as the code of a pull request is: its end
    /// changes no file (decision 0090).
    pub read_only: bool,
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
        let active_decision = self
            .files
            .get(self.active_file)
            .and_then(|f| f.hunks.get(self.active_hunk))
            .map(|h| h.decision);
        let active_reason = self.reason_of(self.active_file, self.active_hunk);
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
                    deletes: x.deletes(),
                    active: i == self.active_file,
                })
                .collect(),
            active_file: self.active_file,
            active_hunk: self.active_hunk,
            active_decision,
            recommended: true,
            active_reason: active_reason.map(str::to_owned),
            note: self.note.clone(),
            list: self.list.clone(),
        }
    }
    /// Makes hunk `hunk` of file `file` the active one. Returns `false`
    /// when there is no such file.
    pub fn select(&mut self, file: usize, hunk: usize) -> bool {
        if file >= self.files.len() {
            return false;
        }
        (self.active_file, self.active_hunk) = (file, hunk);
        true
    }
    fn jump(&mut self, file: usize, hunk: usize) -> bool {
        self.select(file, hunk)
    }
    fn set_hunk(&mut self, d: HunkDecision) -> bool {
        let Some(file) = self.files.get_mut(self.active_file) else {
            return false;
        };
        let Some(h) = file.hunks.get_mut(self.active_hunk) else {
            return false;
        };
        h.decision = d;
        file.reasons.remove(&(h.diff.old_start, h.diff.old_count));
        true
    }
    fn set_file(&mut self, d: HunkDecision) {
        if let Some(f) = self.files.get_mut(self.active_file) {
            f.hunks.iter_mut().for_each(|h| h.decision = d);
            f.reasons.clear();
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

#[path = "review_delete.rs"]
mod delete;
#[path = "review_edit.rs"]
mod edit;
#[path = "review_update.rs"]
mod update;
pub use delete::{Deletion, DeletionError};
pub use edit::{DiffSide, MAX_REASON_CHARS, clean_reason};
pub use update::BaseLines;

#[cfg(test)]
#[path = "review_tests.rs"]
mod tests;
