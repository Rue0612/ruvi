//! Reading a pull request on the map of a review (decision 0090). The review
//! is Ruvi's own and only read: it has no tab with drafts, its end writes no
//! file, and its answers stay in memory while Ruvi is open.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use ruvi_core::editor::{BufferId, EditorState, TabId};
use ruvi_core::flow::map::GROUP_ID_PREFIX;
use ruvi_core::flow::{FlowNodeState, FlowPaths, HOST_OWNER};
use ruvi_core::pull_request::{CodeChange, CodeFile, PullRequestCode, PullRequestText};
use ruvi_core::review::{HunkDecision, ReviewFile, ReviewSession};
use ruvi_core::visible_text::visible_text;

use super::host_ui::PluginUi;
use super::pull_comment::{CommentWay, Comments};
pub(crate) use super::pull_end::ReadingEnd;
use super::pull_end::notes_of;
use super::pull_explain::{explanations, introduction};
use super::pull_nodes::{answer_of, file_nodes, map_of};
use super::pull_paths::path_nodes;
use super::pull_steps::Explained;
use super::review::PluginReviews;
use super::review_actions::Tally;
use super::review_runs::when_in;
use crate::config::ReviewMap;

/// The command that gets one (`:pullrequest {number} [base]`).
pub(crate) const READ: &str = "pull_request.read";
/// Told when something would change the code of a pull request.
pub(super) const ONLY_READ: &str = "Reading only: nothing here changes the code";
/// Told on the first box when nothing waits.
const ALL_READ: &str = "You read all of it: <leader>hf shows your notes";
/// Why explanations are of no use when none of their places changed.
const ABOUT_OTHERS: &str = "they are about none of these changes";
/// What the answers count.
const FILE: &str = "file";
const STEP: &str = "step";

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
    /// What its author says about it.
    pub(super) text: Option<PullRequestText>,
    /// The first of that.
    pub(super) introduction: Option<String>,
    /// Its steps, when its author's agent explained it (decision 0093).
    pub(super) explained: Option<Explained>,
    /// Whether the map shows its files by folder, and not its steps.
    pub(super) by_folder: bool,
    /// Why there are none, when there is an explanation.
    pub(super) unreadable: Option<String>,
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
    closed: BTreeMap<(String, u32), (String, Tally, Vec<ReviewFile>)>,
    /// How the map of the next one shows: as the last one did.
    by_folder: bool,
    pub(super) comments: Comments,
}

impl PullReadings {
    /// Takes `review_map` from `config.toml`.
    pub(super) fn set_look(&mut self, look: ReviewMap) {
        self.by_folder = look == ReviewMap::Folders;
    }

    /// Gives the map of review `id` its other look.
    pub(super) fn switch(&mut self, id: u64) {
        if let Some(reading) = self.open.get_mut(&id) {
            reading.by_folder = !reading.by_folder;
            self.by_folder = reading.by_folder;
        }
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

    /// What the answers to review `id` are about.
    fn unit(&self, id: u64) -> &'static str {
        let reading = self.reading(id);
        let steps = reading.and_then(PullReading::steps);
        if steps.is_some() { STEP } else { FILE }
    }

    /// The answers to review `id` so far: one for each step when its map
    /// shows steps.
    pub(super) fn tally(&self, id: u64) -> Tally {
        self.tally_of(id, self.reading(id).and_then(PullReading::steps))
    }

    /// The answers to review `id` so far, one for each step when it has any,
    /// however its map shows: the list counts steps.
    fn tally_in_list(&self, id: u64) -> Tally {
        self.tally_of(id, self.reading(id).and_then(|r| r.explained.as_ref()))
    }

    fn tally_of(&self, id: u64, steps: Option<&Explained>) -> Tally {
        let Some(session) = self.store().sessions().iter().find(|s| s.id == id) else {
            return Tally::default();
        };
        match steps {
            Some(steps) => Tally::of_answers(steps.answers(session)),
            None => Tally::of(session),
        }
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
        let tally = self.tally_in_list(id);
        let session = self.store.remove(id);
        if let Some((session, reading)) = session.zip(self.readings.open.remove(&id)) {
            let key = (reading.repository, reading.number);
            self.readings
                .closed
                .insert(key, (reading.commit, tally, session.files));
        }
        true
    }

    /// The commit of pull request `number` of `repository` that the user read
    /// last, and their answers. `None` when they opened none since Ruvi
    /// started.
    pub(super) fn progress(&self, repository: &str, number: u32) -> Option<(&str, Tally)> {
        if let Some(id) = self.reads(repository, number) {
            return Some((&self.reading(id)?.commit, self.tally_in_list(id)));
        }
        let key = (repository.to_owned(), number);
        let (commit, tally, _) = self.readings.closed.get(&key)?;
        Some((commit, *tally))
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
        // What the author says can change without a commit.
        let is_same = |r: &PullReading| {
            let says_same = code.text.is_none() || r.text == code.text;
            r.commit == commit && r.base == code.base && says_same
        };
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
        // Reading starts where something happens, not at what it is about.
        let mut flows = self.flows.sessions().iter();
        let paths = flows
            .find(|f| f.id == map.flow)
            .and_then(|f| f.paths.as_ref());
        if let Some(first) = paths.and_then(|paths| paths.paths.first()) {
            map.view.selected = Some(format!("{GROUP_ID_PREFIX}{}", first.label));
        }
        if go {
            let _ = editor.switch_tab(tab);
            // The map is on the screen now, not only wanted there.
            let _ = self.sync_maps(editor);
        }
        let tally = self.reviews.tally(review);
        let answered = tally.accepted + tally.rejected;
        if answered > 0 {
            let all = answered + tally.pending;
            return Some(format!(
                "{name}: {} of {all} {}s wait for you",
                tally.pending,
                self.reviews.unit(review)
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
        for old in closed.into_iter().flat_map(|(.., files)| files) {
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
        let sessions = self.reviews.store.sessions();
        let session = sessions.iter().find(|s| s.id == review);
        let session = session.expect("just inserted");
        let body = code.text.as_ref().map(|text| text.body.as_str());
        let introduction = body.and_then(introduction);
        let (explained, unreadable) = match body.and_then(explanations) {
            None => (None, None),
            Some(Err(why)) => (None, Some(why)),
            Some(Ok(said)) => match Explained::new(&said, session, &code) {
                Some(explained) => (Some(explained), None),
                None => (None, Some(ABOUT_OTHERS.to_owned())),
            },
        };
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
            subject: code
                .text
                .as_ref()
                .map_or(code.subject, |text| text.title.clone()),
            commit: code.commit,
            page,
            text: code.text.clone(),
            introduction,
            explained,
            by_folder: self.reviews.readings.by_folder,
            unreadable,
        };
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
        let number = self.reviews.reading(id)?.number;
        let (tally, unit) = (self.reviews.tally(id), self.reviews.unit(id));
        let all = tally.accepted + tally.rejected + tally.pending;
        let _ = self.close_map_of(id, editor);
        let left = match tally.pending {
            0 => "all of it read".to_owned(),
            n => format!("{n} of {all} {unit}s not read"),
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
        let mut end = ReadingEnd {
            repository: reading.repository.clone(),
            number: reading.number,
            page: reading.page.clone(),
            commit: reading.commit.clone(),
            tally: self.reviews.tally(id),
            unit: self.reviews.unit(id),
            notes: files
                .flat_map(|(facts, file)| notes_of(&facts.path, file))
                .collect(),
            after_last,
            comment_way: CommentWay::Nobody,
        };
        let (repository, comment) = (&reading.repository, end.comment());
        end.comment_way = (self.reviews).comment_way(repository, end.number, &comment);
        Some(end)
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
        Self::of_answers(files.iter().map(answer_of))
    }

    fn of_answers(answers: impl IntoIterator<Item = HunkDecision>) -> Self {
        let mut tally = Self::default();
        for answer in answers {
            *match answer {
                HunkDecision::Accepted => &mut tally.accepted,
                HunkDecision::Rejected => &mut tally.rejected,
                HunkDecision::Pending => &mut tally.pending,
            } += 1;
        }
        tally
    }
}

/// The map's own nodes for `session`, when it is only read, and the paths
/// they are on when it shows steps.
pub(super) fn nodes_of(
    session: &ReviewSession,
    reviews: &PluginReviews,
) -> Option<(Vec<FlowNodeState>, Option<FlowPaths>)> {
    let reading = reviews.reading(session.id)?;
    Some(match reading.steps() {
        Some(explained) => {
            let (nodes, paths) = path_nodes(explained, session, reading);
            (nodes, Some(paths))
        }
        None => (file_nodes(session, reading), None),
    })
}

#[cfg(test)]
#[path = "pull_read_tests.rs"]
pub(crate) mod tests;
