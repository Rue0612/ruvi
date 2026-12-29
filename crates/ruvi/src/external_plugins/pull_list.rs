//! The tab that lists the open pull requests of the project (decision 0092).
//! A plugin asks for it and reads the list from GitHub; Ruvi says which
//! repository, draws the list and gets the code of the chosen one itself.
//! What the plugin sends is shown as text and never trusted.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::mpsc::Receiver;
use std::time::SystemTime;

use compact_str::CompactString;
use ruvi_core::editor::{BufferId, EditorState, TabId};
use ruvi_core::pull_request::PullRequestText;
use ruvi_core::visible_text::visible_text;
use ruvi_modal::keymap_spec::PULLS_FILETYPE;
use ruvi_protocols::plugin::{PullRequestInfo, PullRequestListParams, PullRequestListResult};
use ruvi_tui::ui::pull_list::{PullCard, PullListView, PullProgress};

use super::pull_explain::explained_steps;
use super::review::PluginReviews;
use crate::app::recovery::age;

const TAB_NAME: &str = "Pull requests";
/// The row of the keys, below the statusline.
const BAR_ROWS: u16 = 1;
/// Longest name of a branch or an author. Git keeps none that is longer.
const MAX_NAME_CHARS: usize = 255;

const ASKING: &str = "Asking GitHub…";
const ASKING_AGAIN: &str = "Asking GitHub again…";

/// The project whose pull requests are listed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Project {
    /// `owner/name` on GitHub.
    pub(crate) repository: String,
    /// The branch it works on.
    pub(crate) base: String,
}

/// Where the project of a list comes from: a thread, because Git answers.
pub(crate) type Finding = Receiver<Result<Project, String>>;

/// Which pull requests show.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Filter {
    #[default]
    Ready,
    Drafts,
    Bots,
    All,
}

impl Filter {
    pub(super) const ORDER: [Self; 4] = [Self::Ready, Self::Drafts, Self::Bots, Self::All];

    const fn name(self) -> &'static str {
        match self {
            Self::Ready => "Ready",
            Self::Drafts => "Drafts",
            Self::Bots => "Bots",
            Self::All => "All",
        }
    }

    /// Said when it shows none.
    const fn none(self) -> &'static str {
        match self {
            Self::Ready => "No pull request is ready to read",
            Self::Drafts => "No drafts",
            Self::Bots => "None from a bot",
            Self::All => "No open pull requests",
        }
    }

    const fn has(self, pull: &PullRequestInfo) -> bool {
        match self {
            Self::Ready => !pull.bot && !pull.draft,
            Self::Drafts => !pull.bot && pull.draft,
            Self::Bots => pull.bot,
            Self::All => true,
        }
    }

    /// The filter `steps` after this one, around the end.
    pub(super) fn after(self, steps: usize) -> Self {
        let at = Self::ORDER.iter().position(|f| *f == self);
        Self::ORDER[(at.unwrap_or(0) + steps) % Self::ORDER.len()]
    }
}

/// What a list waits for.
#[derive(Debug)]
enum Waiting {
    Nothing,
    /// For the app to look for the project.
    Project,
    Finding(Finding),
    /// For the plugin to answer about [`PullList::project`].
    Plugin,
}

/// The last answer of the plugin.
#[derive(Debug)]
struct Listed {
    answer: PullRequestListResult,
    /// The steps of each that is explained, by number.
    steps: BTreeMap<u32, usize>,
    at: SystemTime,
}

/// The list, in a tab of its own.
#[derive(Debug)]
pub(crate) struct PullList {
    pub(super) tab: TabId,
    buffer: BufferId,
    /// Where the user was before.
    pub(super) came_from: TabId,
    pub(crate) plugin: String,
    pub(super) project: Option<Project>,
    waiting: Waiting,
    listed: Option<Listed>,
    /// Why the last question got no list.
    problem: Option<String>,
    filter: Filter,
    /// The number of the selected one, which may not show.
    selected: Option<u32>,
    /// The first card on the screen.
    first: usize,
}

/// The list on the screen, if any: there is one, whichever plugin brings it.
#[derive(Debug, Default)]
pub(crate) struct PullLists {
    pub(super) list: Option<PullList>,
    /// The keys shown under the list, from `[keymaps]`.
    pub(super) hints: Vec<(String, &'static str)>,
    changed: bool,
}

/// `first`, moved as little as needed for `selected` to be one of the `room`
/// cards on the screen.
fn scrolled(first: usize, selected: usize, room: usize) -> usize {
    first.clamp((selected + 1).saturating_sub(room), selected)
}

/// The start of a name that is too long. Its end shows that it was cut, and
/// can't be in the name of a branch that Ruvi asks for.
fn short(name: String) -> String {
    match name.char_indices().nth(MAX_NAME_CHARS) {
        Some((end, _)) => format!("{}…", &name[..end]),
        None => name,
    }
}

impl PullList {
    /// The pull requests of the filter in use.
    fn shown(&self) -> Vec<&PullRequestInfo> {
        let pulls = self.listed.iter().flat_map(|l| &l.answer.pulls);
        pulls.filter(|pull| self.filter.has(pull)).collect()
    }

    /// The place of the selected one among [`Self::shown`].
    fn place(&self, shown: &[&PullRequestInfo]) -> usize {
        let at = shown.iter().position(|p| Some(p.number) == self.selected);
        at.unwrap_or(0)
    }

    pub(super) fn selected(&self) -> Option<&PullRequestInfo> {
        let shown = self.shown();
        shown.get(self.place(&shown)).copied()
    }

    /// Selects another one: `pick` gets the place of the selected one and
    /// the last one. `room` is how many cards fit.
    pub(super) fn select(&mut self, room: usize, pick: impl FnOnce(usize, usize) -> usize) {
        let shown = self.shown();
        let Some(last) = shown.len().checked_sub(1) else {
            return;
        };
        let at = pick(self.place(&shown), last).min(last);
        self.selected = Some(shown[at].number);
        self.first = scrolled(self.first, at, room);
    }

    pub(super) const fn filter(&self) -> Filter {
        self.filter
    }

    /// Shows the pull requests of `filter`.
    pub(super) fn set_filter(&mut self, filter: Filter, room: usize) {
        self.filter = filter;
        self.first = 0;
        self.select(room, |at, _| at);
    }

    /// Asks for the list again, unless an answer is on its way.
    pub(super) fn refresh(&mut self) {
        if matches!(self.waiting, Waiting::Nothing) {
            self.waiting = Waiting::Project;
        }
    }

    fn fail(&mut self, why: String) {
        self.waiting = Waiting::Nothing;
        self.problem = Some(why);
    }

    /// What the tab shows at `now`, with room for `room` cards.
    pub(super) fn view(
        &self,
        reviews: &PluginReviews,
        room: usize,
        now: SystemTime,
    ) -> PullListView<'_> {
        let shown = self.shown();
        let selected = self.place(&shown);
        let count = |filter: Filter| {
            let pulls = self.listed.iter().flat_map(|l| &l.answer.pulls);
            pulls.filter(|pull| filter.has(pull)).count()
        };
        let pill = |f: Filter| (format!("{} {}", f.name(), count(f)), f == self.filter);
        let repository = self.project.as_ref().map(|p| p.repository.as_str());
        PullListView {
            heading: format!(
                "Plugin {}: {}",
                self.plugin,
                repository.unwrap_or("pull requests")
            ),
            filters: match self.listed {
                Some(_) => Filter::ORDER.map(pill).to_vec(),
                None => Vec::new(),
            },
            cards: shown.iter().map(|p| self.card(p, reviews, now)).collect(),
            selected,
            first: scrolled(self.first, selected, room),
            note: self.note(now),
            words: shown.is_empty().then(|| self.words()),
        }
    }

    fn steps_of(&self, number: u32) -> Option<usize> {
        self.listed.as_ref()?.steps.get(&number).copied()
    }

    fn card<'a>(
        &'a self,
        pull: &'a PullRequestInfo,
        reviews: &PluginReviews,
        now: SystemTime,
    ) -> PullCard<'a> {
        let project = self.project.as_ref();
        let read = project.and_then(|p| reviews.progress(&p.repository, pull.number));
        let kind = match (pull.bot, pull.draft) {
            (true, _) => Some("bot"),
            (_, true) => Some("draft"),
            _ => None,
        };
        let updated = std::time::Duration::from_secs(pull.updated_at);
        let updated = SystemTime::UNIX_EPOCH.checked_add(updated);
        PullCard {
            number: pull.number,
            title: visible_text(&pull.title),
            author: visible_text(&pull.author),
            kind: kind.filter(|_| self.filter == Filter::All),
            base: visible_text(&pull.base),
            is_usual_base: project.is_some_and(|p| p.base == pull.base),
            steps: self.steps_of(pull.number),
            age: updated.map(|then| age_at(then, now)).unwrap_or_default(),
            reading: read.map_or(PullProgress::NotOpened, |(commit, tally)| {
                PullProgress::Opened {
                    good: tally.accepted,
                    bad: tally.rejected,
                    left: tally.pending,
                    has_new_commits: commit != pull.commit,
                }
            }),
        }
    }

    /// Said in place of the cards.
    fn words(&self) -> Cow<'_, str> {
        match (&self.listed, &self.problem) {
            (None, Some(why)) => visible_text(why),
            (None, None) => Cow::Borrowed(ASKING),
            (Some(_), _) => Cow::Borrowed(self.filter.none()),
        }
    }

    /// Where the list is from, and how old it is.
    fn note(&self, now: SystemTime) -> String {
        let Some(listed) = &self.listed else {
            return String::new();
        };
        if !matches!(self.waiting, Waiting::Nothing) {
            return ASKING_AGAIN.to_owned();
        }
        let how = if listed.answer.signed_in {
            "with your sign-in"
        } else {
            "without a sign-in"
        };
        let mut note = format!("Read from GitHub {}, {how}.", age_at(listed.at, now));
        if listed.answer.more {
            let all = listed.answer.pulls.len();
            note = format!("{note} Only the {all} that changed last are here.");
        }
        match &self.problem {
            Some(why) => format!("{} · {note}", visible_text(why)),
            None => note,
        }
    }
}

fn age_at(then: SystemTime, now: SystemTime) -> String {
    age(now.duration_since(then).unwrap_or_default().as_secs())
}

impl PullLists {
    /// The list in the active tab, while its window shows it.
    pub(crate) fn here(&self, editor: &EditorState) -> Option<&PullList> {
        let list = self.list.as_ref()?;
        is_here(list, editor).then_some(list)
    }

    pub(super) fn here_mut(&mut self, editor: &EditorState) -> Option<&mut PullList> {
        let list = self.list.as_mut()?;
        is_here(list, editor).then_some(list)
    }

    /// Goes to the list, for `plugin`, and asks for it again.
    pub(super) fn browse(&mut self, plugin: &str, editor: &mut EditorState) {
        self.changed = true;
        self.forget_closed(editor);
        if let Some(list) = self.list.as_mut().filter(|list| list.plugin == plugin) {
            let from = editor.active_tab_id();
            let _ = editor.switch_tab(list.tab);
            if is_here(list, editor) {
                if from != list.tab {
                    list.came_from = from;
                }
                return list.refresh();
            }
        }
        // Another plugin's, or a file took its window.
        self.close(editor);
        self.list = Some(open_tab(plugin, editor));
    }

    /// Whether the app has to look for the project now.
    pub(crate) fn wants_project(&self) -> bool {
        let list = self.list.as_ref();
        list.is_some_and(|list| matches!(list.waiting, Waiting::Project))
    }

    /// Waits for the project that a thread looks for.
    pub(crate) fn wait_for(&mut self, finding: Finding) {
        if let Some(list) = &mut self.list {
            list.waiting = Waiting::Finding(finding);
        }
    }

    /// The project, once the thread found it, or why there is none.
    pub(crate) fn take_project(&self) -> Option<Result<Project, String>> {
        match &self.list.as_ref()?.waiting {
            Waiting::Finding(finding) => finding.try_recv().ok(),
            _ => None,
        }
    }

    /// Takes the project of the list. Returns the plugin to ask, and what.
    pub(crate) fn found(
        &mut self,
        project: Result<Project, String>,
    ) -> Option<(String, PullRequestListParams)> {
        self.changed = true;
        let list = self.list.as_mut()?;
        let project = match project {
            Ok(project) => project,
            Err(why) => {
                list.fail(why);
                return None;
            }
        };
        let repository = project.repository.clone();
        let known = list.project.replace(project);
        if known.is_some_and(|known| known.repository != repository) {
            list.listed = None;
        }
        list.waiting = Waiting::Plugin;
        Some((list.plugin.clone(), PullRequestListParams { repository }))
    }

    /// Takes the answer of `plugin` about `repository`, if the list waits for
    /// that one.
    pub(super) fn listed(
        &mut self,
        plugin: &str,
        repository: &str,
        result: Result<PullRequestListResult, String>,
        now: SystemTime,
    ) {
        let asked = self.list.as_mut().filter(|list| {
            let project = list.project.as_ref();
            matches!(list.waiting, Waiting::Plugin)
                && list.plugin == plugin
                && project.is_some_and(|p| p.repository == repository)
        });
        let Some(list) = asked else {
            return;
        };
        self.changed = true;
        let mut answer = match result {
            Ok(answer) => answer,
            Err(why) => return list.fail(why),
        };
        let mut seen = BTreeSet::from([0]);
        answer.pulls.retain(|pull| seen.insert(pull.number));
        for pull in &mut answer.pulls {
            let text = PullRequestText::new(&pull.title, &pull.body);
            (pull.title, pull.body) = (text.title, text.body);
            pull.author = short(std::mem::take(&mut pull.author));
            pull.base = short(std::mem::take(&mut pull.base));
        }
        list.waiting = Waiting::Nothing;
        list.problem = None;
        let steps = answer.pulls.iter();
        let steps = steps.filter_map(|p| Some((p.number, explained_steps(&p.body)?)));
        let (steps, at) = (steps.collect(), now);
        list.listed = Some(Listed { answer, steps, at });
    }

    /// Closes the list and goes back to where the user was.
    pub(super) fn close(&mut self, editor: &mut EditorState) {
        let Some(list) = self.list.take() else {
            return;
        };
        if !editor.tabs().contains_key(&list.tab) {
            return;
        }
        let was_here = editor.active_tab_id() == list.tab;
        if editor.tab_order() == [list.tab] {
            let _ = editor.new_tab();
        }
        let _ = editor.close_tab_by_id(list.tab);
        let _ = editor.delete_buffer(list.buffer, true);
        if was_here {
            let _ = editor.switch_tab(list.came_from);
        }
    }

    /// Forgets the list when its tab closed.
    pub(super) fn forget_closed(&mut self, editor: &mut EditorState) {
        let tabs = editor.tabs();
        if let Some(list) = self.list.take_if(|list| !tabs.contains_key(&list.tab)) {
            let _ = editor.delete_buffer(list.buffer, true);
        }
    }

    /// Whether the list changed since the last call.
    pub(super) fn take_changed(&mut self) -> bool {
        std::mem::take(&mut self.changed)
    }
}

fn is_here(list: &PullList, editor: &EditorState) -> bool {
    list.tab == editor.active_tab_id() && list.buffer == editor.active_buffer_id()
}

/// A tab for the list of `plugin`, which waits for the project.
fn open_tab(plugin: &str, editor: &mut EditorState) -> PullList {
    let came_from = editor.active_tab_id();
    let tab = editor.new_tab();
    let window = editor.active_window().id;
    let buffer = editor.active_buffer_id();
    let _ = editor.set_scratch(buffer);
    let _ = editor.set_unsaved_name(buffer, Some(CompactString::new(TAB_NAME)));
    let _ = editor.set_view_buffer(buffer);
    if let Some(buf) = editor.buffer_mut(buffer) {
        buf.set_filetype(Some(CompactString::new(PULLS_FILETYPE)));
    }
    let _ = editor.hide_window_gutter(window);
    let _ = editor.set_tab_dock_rows(tab, BAR_ROWS);
    PullList {
        tab,
        buffer,
        came_from,
        plugin: plugin.to_owned(),
        project: None,
        waiting: Waiting::Project,
        listed: None,
        problem: None,
        filter: Filter::default(),
        selected: None,
        first: 0,
    }
}

#[cfg(test)]
#[path = "pull_list_tests.rs"]
mod tests;
