//! Reading a pull request on the map of a review (decision 0090). The review
//! is Ruvi's own and only read: it has no tab with drafts, its end writes no
//! file, and its answers stay in memory while Ruvi is open.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use ruvi_core::editor::{BufferId, EditorState, TabId};
use ruvi_core::flow::HOST_OWNER;
use ruvi_core::pull_request::{CodeChange, CodeFile, PullRequestCode};
use ruvi_core::review::{HunkDecision, ReviewFile, ReviewSession};
use ruvi_core::visible_text::visible_text;

use super::host_ui::PluginUi;
use super::pull_nodes::{answer_of, file_nodes, map_of};
use super::review::PluginReviews;
use super::review_actions::Tally;
use super::review_runs::when_in;

/// The command that gets one (`:pullrequest {number} [base]`).
pub(crate) const READ: &str = "pull_request.read";
/// Told when something would change the code of a pull request.
pub(super) const ONLY_READ: &str = "Reading only: nothing here changes the code";
/// Told on the first box when nothing waits.
const ALL_READ: &str = "You read all of it: <leader>hf shows your notes";
/// Characters of a commit's name that tell it from the others.
const SHORT_COMMIT: usize = 7;

/// What Ruvi knows of a file of a pull request beside its text.
#[derive(Clone, Debug)]
pub(super) struct FileFacts {
    pub(super) path: String,
    pub(super) change: CodeChange,
    pub(super) notes: Vec<String>,
    /// When it runs without anyone calling it (decision 0038).
    pub(super) runs: Option<&'static str>,
}

/// The pull request that a review reads.
#[derive(Clone, Debug)]
pub(super) struct PullReading {
    pub(super) number: u32,
    repository: String,
    pub(super) base: String,
    pub(super) is_usual_base: bool,
    /// Its title, or what its first commit says when no list brought one.
    pub(super) subject: String,
    commit: String,
    page: String,
    /// One for each file of the review, in its order.
    pub(super) files: Vec<FileFacts>,
}

impl PullReading {
    /// What it compares: `#426 → main`.
    fn name(&self) -> String {
        format!("#{} → {}", self.number, self.base)
    }

    /// The files that run by themselves, by index.
    pub(super) fn running(&self) -> BTreeSet<usize> {
        let files = self.files.iter().enumerate();
        let runs = files.filter(|(_, file)| file.runs.is_some());
        runs.map(|(index, _)| index).collect()
    }
}

/// The pull requests on the screen, and the answers to those that were.
#[derive(Clone, Debug, Default)]
pub(super) struct PullReadings {
    /// By review id.
    open: BTreeMap<u64, PullReading>,
    /// By repository and number, with the commit that was read.
    closed: BTreeMap<(String, u32), (String, Vec<ReviewFile>)>,
}

/// What the user thinks of a pull request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ReadingEnd {
    pub(crate) number: u32,
    pub(crate) page: String,
    commit: String,
    /// Its files, by answer.
    pub(crate) tally: Tally,
    /// Where a change is needed (`path:line`), and why.
    pub(crate) notes: Vec<(String, String)>,
    /// Whether it shows by itself after the last answer.
    pub(crate) after_last: bool,
}

impl ReadingEnd {
    /// The notes, to paste where the author reads.
    pub(crate) fn text(&self) -> String {
        let commit = self.commit.get(..SHORT_COMMIT).unwrap_or(&self.commit);
        let mut text = format!("Notes on {} at {commit}:\n\n", self.page);
        for (place, why) in &self.notes {
            let _ = writeln!(text, "- `{place}`: {why}");
        }
        match self.tally.pending {
            0 => {}
            1 => text.push_str("\nNot read yet: 1 file.\n"),
            n => {
                let _ = writeln!(text, "\nNot read yet: {n} files.");
            }
        }
        text
    }
}

/// The folder that the files of a pull request are shown in. There is none:
/// its name can't be taken for a file of the project.
fn shown_root(code: &PullRequestCode) -> PathBuf {
    [
        "github.com",
        &code.repository,
        "pull",
        &code.number.to_string(),
    ]
    .iter()
    .collect()
}

fn review_file(root: &Path, file: &CodeFile) -> ReviewFile {
    let path = root.join(&file.path);
    if file.change == CodeChange::Removed {
        return ReviewFile::deletion_from(path, &file.before);
    }
    let mut shown = ReviewFile::from_texts(path, None, None, &file.before, &file.after);
    shown.given_base = true;
    shown
}

/// Where a change is needed in `file`, and why: one note for each reason.
fn notes_of(path: &str, file: &ReviewFile) -> Vec<(String, String)> {
    let mut notes: Vec<(String, String)> = Vec::new();
    for hunk in &file.hunks {
        let diff = hunk.diff;
        let why = file.reasons.get(&(diff.old_start, diff.old_count));
        let Some(why) = why.filter(|_| hunk.decision == HunkDecision::Rejected) else {
            continue;
        };
        if !notes.iter().any(|(_, known)| known == why) {
            let line = if file.deletes() {
                diff.old_start
            } else {
                diff.new_start
            };
            notes.push((format!("{path}:{}", line + 1), why.clone()));
        }
    }
    notes
}

impl PluginReviews {
    /// Whether review `id` is only read.
    pub(super) fn is_read_only(&self, id: u64) -> bool {
        let mut sessions = self.store().sessions().iter();
        sessions.any(|s| s.id == id && s.read_only)
    }

    /// The pull request that review `id` reads.
    pub(super) fn reading(&self, id: u64) -> Option<&PullReading> {
        self.readings.open.get(&id)
    }

    /// What the statusline calls file `file` of read review `id`.
    pub(super) fn name_of_read(&self, id: u64, file: usize) -> Option<String> {
        let reading = self.reading(id)?;
        let path = visible_text(&reading.files.get(file)?.path);
        Some(format!("{}: {path}", reading.name()))
    }

    /// Takes review `id` off the screen and keeps its answers. Returns
    /// whether it was one that is only read.
    pub(super) fn close_reading(&mut self, id: u64) -> bool {
        if !self.is_read_only(id) {
            return false;
        }
        let session = self.store.remove(id);
        if let Some((session, reading)) = session.zip(self.readings.open.remove(&id)) {
            let key = (reading.repository, reading.number);
            self.readings
                .closed
                .insert(key, (reading.commit, session.files));
        }
        true
    }

    /// The commit of pull request `number` of `repository` that the user read
    /// last, and their answers. `None` when they opened none since Ruvi
    /// started.
    pub(super) fn progress(&self, repository: &str, number: u32) -> Option<(&str, Tally)> {
        if let Some(id) = self.reads(repository, number) {
            let mut sessions = self.store().sessions().iter();
            let session = sessions.find(|s| s.id == id)?;
            let commit = &self.reading(id)?.commit;
            return Some((commit, Tally::of_files(&session.files)));
        }
        let key = (repository.to_owned(), number);
        let (commit, files) = self.readings.closed.get(&key)?;
        Some((commit, Tally::of_files(files)))
    }

    /// The review that reads pull request `number` of `repository`.
    fn reads(&self, repository: &str, number: u32) -> Option<u64> {
        let mut open = self.readings.open.iter();
        open.find(|(_, r)| r.number == number && r.repository == repository)
            .map(|(id, _)| *id)
    }
}

impl PluginUi {
    /// Shows the code of a pull request on a map in a tab of its own, and
    /// goes there when `go`. The answers of an earlier reading stay on the
    /// changes that still do the same (decision 0050). Returns what to say.
    pub(crate) fn read_pull(
        &mut self,
        code: PullRequestCode,
        go: bool,
        editor: &mut EditorState,
    ) -> Option<String> {
        let (name, commit) = (format!("#{}", code.number), code.commit.clone());
        let open = self.reviews.reads(&code.repository, code.number);
        let is_same = |r: &PullReading| r.commit == commit && r.base == code.base;
        if let Some(id) = open
            && self.reviews.reading(id).is_some_and(is_same)
        {
            if let Some(tab) = self.map_of_review(id).filter(|_| go) {
                let _ = editor.switch_tab(tab);
            }
            return Some(format!("{name} has no new commits"));
        }
        let back = open.and_then(|id| self.close_map_of(id, editor));
        let review = match self.open_reading(code) {
            Ok(review) => review,
            Err(why) => return Some(why),
        };
        let _ = self.sync_maps(editor);
        let tab = self.map_of_review(review)?;
        self.name_map(tab, review, editor);
        let map = self.maps.tabs.iter_mut().find(|map| map.tab == tab)?;
        if let Some(back) = back {
            map.came_from = back;
        }
        if go {
            let _ = editor.switch_tab(tab);
            // The map is on the screen now, not only wanted there.
            let _ = self.sync_maps(editor);
        }
        let tally = Tally::of(self.reviews.store.get_mut(review)?);
        let answered = tally.accepted + tally.rejected;
        if answered > 0 {
            let all = answered + tally.pending;
            return Some(format!(
                "{name}: {} of {all} files wait for you",
                tally.pending
            ));
        }
        (!go).then(|| format!("{name} is ready in another tab"))
    }

    /// Makes the review and its map. Its tab opens with the next sync.
    fn open_reading(&mut self, code: PullRequestCode) -> Result<u64, String> {
        let root = shown_root(&code);
        let mut files: Vec<_> = code.files.iter().map(|f| review_file(&root, f)).collect();
        let key = (code.repository.clone(), code.number);
        let closed = self.reviews.readings.closed.get(&key);
        for old in closed.into_iter().flat_map(|(_, files)| files) {
            if let Some(file) = files.iter_mut().find(|file| file.path == old.path) {
                file.take_over(old);
            }
        }
        let review = self.reviews.store.insert(ReviewSession {
            plugin: HOST_OWNER.to_owned(),
            title: format!("#{}", code.number),
            root,
            files,
            read_only: true,
            ..ReviewSession::default()
        });
        let page = code.page();
        let mut when = when_in(&code.manifests);
        let facts = code.files.into_iter().map(|file| FileFacts {
            // A file that goes runs no more.
            runs: (file.change != CodeChange::Removed)
                .then(|| when(&file.path))
                .flatten(),
            path: file.path,
            change: file.change,
            notes: file.notes,
        });
        let reading = PullReading {
            files: facts.collect(),
            number: code.number,
            repository: code.repository,
            base: code.base,
            is_usual_base: code.is_usual_base,
            subject: code.text.map_or(code.subject, |text| text.title),
            commit: code.commit,
            page,
        };
        let sessions = self.reviews.store.sessions();
        let session = sessions.iter().find(|s| s.id == review);
        let session = session.expect("just inserted");
        let opened = self.flows.open_own(map_of(session, &reading));
        self.reviews.readings.open.insert(review, reading);
        if let Err(why) = opened {
            self.reviews.close_reading(review);
            return Err(why);
        }
        Ok(review)
    }

    /// The map tab of review `id`.
    fn map_of_review(&self, id: u64) -> Option<TabId> {
        let flows = self.flows.sessions().iter();
        let mut flows = flows.filter(|flow| super::arrivals::review_of(flow) == Some(id));
        self.maps.tab_of(flows.next()?.id)
    }

    /// Calls the map in `tab` what it compares, for the statusline.
    fn name_map(&self, tab: TabId, review: u64, editor: &mut EditorState) {
        let map = self.maps.tabs.iter().find(|map| map.tab == tab);
        if let Some((map, reading)) = map.zip(self.reviews.reading(review)) {
            let name = reading.name();
            let _ = editor.set_unsaved_name(map.buffer, Some(name));
        }
    }

    /// Closes the map of read review `id`. Returns the tab that the user was
    /// in before it.
    fn close_map_of(&mut self, id: u64, editor: &mut EditorState) -> Option<TabId> {
        let tab = self.map_of_review(id);
        let map = self.maps.tabs.iter().find(|map| Some(map.tab) == tab);
        let back = map.map(|map| map.came_from);
        let was_here = tab == Some(editor.active_tab_id());
        self.reviews.close_reading(id);
        let _ = self.sync_maps(editor);
        if was_here {
            super::map_review::leave_ended_map(back, editor);
        }
        back
    }

    /// Closes the pull request that review `id` reads, and says how to go on.
    pub(super) fn quit_reading(&mut self, id: u64, editor: &mut EditorState) -> Option<String> {
        let (number, all) = self
            .reviews
            .reading(id)
            .map(|r| (r.number, r.files.len()))?;
        let pending = Tally::of(self.reviews.store.get_mut(id)?).pending;
        let _ = self.close_map_of(id, editor);
        let left = match pending {
            0 => "all of it read".to_owned(),
            n => format!("{n} of {all} files not read"),
        };
        Some(format!(
            "Closed #{number}, {left}. `:pullrequest {number}` opens it again with your answers"
        ))
    }

    /// Closes the pull requests whose map the user closed.
    pub(super) fn drop_readings_without_map(&mut self) -> bool {
        let read = self.reviews.readings.open.keys().copied();
        let gone: Vec<u64> = read
            .filter(|id| self.map_of_review(*id).is_none())
            .collect();
        for id in &gone {
            self.reviews.close_reading(*id);
        }
        !gone.is_empty()
    }

    /// What the user thinks of the pull request that review `id` reads.
    pub(super) fn end_of_reading(&self, id: u64, after_last: bool) -> Option<ReadingEnd> {
        let reading = self.reviews.reading(id)?;
        let session = self
            .reviews
            .store()
            .sessions()
            .iter()
            .find(|s| s.id == id)?;
        let files = reading.files.iter().zip(&session.files);
        Some(ReadingEnd {
            number: reading.number,
            page: reading.page.clone(),
            commit: reading.commit.clone(),
            tally: Tally::of(session),
            notes: files
                .flat_map(|(facts, file)| notes_of(&facts.path, file))
                .collect(),
            after_last,
        })
    }

    /// Whether `buffer` shows the code of a pull request, which no plugin
    /// gets: it is a stranger's, and an agent would read it as orders.
    pub(super) fn is_strangers_code(&self, buffer: BufferId) -> bool {
        let shown = self.maps.tabs.iter().filter_map(|map| map.code.as_ref());
        shown
            .filter(|code| self.reviews.is_read_only(code.review))
            .any(|code| code.copy == buffer)
    }

    /// `<CR>` on the first box of review `id` when no file waits.
    pub(super) fn nothing_waits(&self, id: u64) -> Option<String> {
        self.reviews.is_read_only(id).then(|| ALL_READ.to_owned())
    }
}

impl Tally {
    /// The answers about the files of a pull request.
    pub(super) fn of_files(files: &[ReviewFile]) -> Self {
        let mut tally = Self::default();
        for file in files {
            *match answer_of(file) {
                HunkDecision::Accepted => &mut tally.accepted,
                HunkDecision::Rejected => &mut tally.rejected,
                HunkDecision::Pending => &mut tally.pending,
            } += 1;
        }
        tally
    }
}

/// The map's own nodes for the files of `session`, when it is only read.
pub(super) fn nodes_of(
    session: &ReviewSession,
    reviews: &PluginReviews,
) -> Option<Vec<ruvi_core::flow::FlowNodeState>> {
    Some(file_nodes(session, reviews.reading(session.id)?))
}

#[cfg(test)]
#[path = "pull_read_tests.rs"]
pub(crate) mod tests;
