//! What the keys and clicks of the list of pull requests do (decision 0092),
//! and how it is drawn.

use std::time::SystemTime;

use ruvi_core::editor::EditorState;
use ruvi_core::pull_request::{PullRequestText, page_of};
use ruvi_modal::KeymapRegistry;
use ruvi_modal::keymap_spec::{DefaultBinding, PULLS_CONTEXT, PULLS_FILETYPE};
use ruvi_protocols::plugin::PullRequestListParams;
use ruvi_tui::ui::pull_list::{
    PullListHit, PullListView, cards_that_fit, hit_test_pull_list, render_pull_list,
};
use ruvi_tui::ui::review::render_key_bar;
use ruvi_tui::ui::{CellGrid, UiTheme};

use super::Externals;
use super::browser::open_page;
use super::chat_tab::chat_area;
use super::host_ui::PluginUi;
use super::key_hints::keys_of;
use super::map_tab::bar_area;
use super::pull_filter::Filter;

/// Selects the next pull request.
pub(super) const NEXT: &str = "pull_requests.next";
/// Selects the previous pull request.
const PREV: &str = "pull_requests.prev";
/// Selects the first pull request.
const FIRST: &str = "pull_requests.first";
/// Selects the last pull request.
pub(super) const LAST: &str = "pull_requests.last";
/// Opens the selected one on the review's map.
pub(super) const REVIEW: &str = "pull_requests.review";
/// Opens the page of the selected one in the browser.
const PAGE: &str = "pull_requests.open_page";
/// Reads the list again.
pub(super) const REFRESH: &str = "pull_requests.refresh";
/// Shows the next filter.
pub(super) const NEXT_FILTER: &str = "pull_requests.next_filter";
/// Shows the previous filter.
pub(super) const PREV_FILTER: &str = "pull_requests.prev_filter";
/// Closes the list.
pub(super) const CLOSE: &str = "pull_requests.close";

const fn key(keys: &'static str, action: &'static str, desc: &'static str) -> DefaultBinding {
    DefaultBinding {
        context: PULLS_CONTEXT,
        keys,
        action,
        desc,
    }
}

/// Default keys of the list.
pub(crate) const KEYS: &[DefaultBinding] = &[
    key("j", NEXT, "Next pull request"),
    key("<Down>", NEXT, "Next pull request"),
    key("k", PREV, "Previous pull request"),
    key("<Up>", PREV, "Previous pull request"),
    key("gg", FIRST, "First pull request"),
    key("G", LAST, "Last pull request"),
    key("<CR>", REVIEW, "Review the pull request"),
    key("o", PAGE, "Open the pull request on GitHub"),
    key("r", REFRESH, "Read the list again"),
    key("<Tab>", NEXT_FILTER, "Next filter"),
    key("<S-Tab>", PREV_FILTER, "Previous filter"),
    key("q", CLOSE, "Close the list"),
];

/// The commands named under the list, with a word for each.
const HINTS: &[(&str, &str)] = &[
    (REVIEW, "review"),
    (PAGE, "open on GitHub"),
    (REFRESH, "refresh"),
    (NEXT_FILTER, "next filter"),
    (CLOSE, "close"),
];

/// Told when one of the keys runs outside a list.
const NO_LIST: &str = "No list of pull requests in this tab";
const NONE_SELECTED: &str = "No pull request is selected";
const PAGE_OPENED: &str = "Its page is in your browser";

/// A pull request that the user wants to read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WantedPull {
    pub(crate) number: u32,
    /// Where the list is from: its code can't come from another one.
    pub(crate) repository: String,
    pub(crate) base: String,
    pub(crate) text: PullRequestText,
}

/// What a key of the list asks of the app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PullListCommand {
    /// Done; show the message when there is one.
    Done(Option<String>),
    Review(Box<WantedPull>),
}

/// Whether `id` is one of the commands of the list.
#[must_use]
pub(crate) fn is_pull_list_command(id: &str) -> bool {
    KEYS.iter().any(|k| k.action == id)
}

fn room(editor: &EditorState) -> usize {
    cards_that_fit(chat_area(editor))
}

impl PluginUi {
    /// Runs command `id` of the list in the active tab.
    pub(crate) fn pull_list_command(
        &mut self,
        id: &str,
        editor: &mut EditorState,
    ) -> PullListCommand {
        let room = room(editor);
        let Some(list) = self.pulls.here_mut(editor) else {
            return PullListCommand::Done(Some(NO_LIST.to_owned()));
        };
        match id {
            NEXT => list.select(room, |at, _| at.saturating_add(1)),
            PREV => list.select(room, |at, _| at.saturating_sub(1)),
            FIRST => list.select(room, |_, _| 0),
            LAST => list.select(room, |_, last| last),
            NEXT_FILTER => list.set_filter(list.filter().after(1), room),
            PREV_FILTER => {
                let back = Filter::ORDER.len() - 1;
                list.set_filter(list.filter().after(back), room);
            }
            REFRESH => list.refresh(),
            CLOSE => self.pulls.close(editor),
            REVIEW | PAGE => {
                let Some(wanted) = self.wanted_pull(editor) else {
                    return PullListCommand::Done(Some(NONE_SELECTED.to_owned()));
                };
                if id == REVIEW {
                    return PullListCommand::Review(Box::new(wanted));
                }
                return PullListCommand::Done(Some(self.open_pull_page(&wanted)));
            }
            _ => {}
        }
        PullListCommand::Done(None)
    }

    /// The selected pull request.
    fn wanted_pull(&self, editor: &EditorState) -> Option<WantedPull> {
        let list = self.pulls.here(editor)?;
        let pull = list.selected()?;
        Some(WantedPull {
            number: pull.number,
            repository: list.project.as_ref()?.repository.clone(),
            base: pull.base.clone(),
            text: PullRequestText {
                is_cut: pull.body_cut,
                ..PullRequestText::new(&pull.title, &pull.body)
            },
        })
    }

    /// Opens a page whose address is Ruvi's, not the plugin's.
    fn open_pull_page(&self, wanted: &WantedPull) -> String {
        let page = page_of(&wanted.repository, wanted.number);
        match open_page(&page, &self.browser) {
            Ok(()) => PAGE_OPENED.to_owned(),
            Err(why) => format!("{why}: {page}"),
        }
    }

    /// Moves the selection of the list in the active tab. Returns whether
    /// there is one.
    pub(crate) fn select_pull(
        &mut self,
        editor: &EditorState,
        pick: impl FnOnce(usize, usize) -> usize,
    ) -> bool {
        let room = room(editor);
        let list = self.pulls.here_mut(editor);
        list.map(|list| list.select(room, pick)).is_some()
    }

    fn pull_list_view(&self, editor: &EditorState) -> Option<PullListView<'_>> {
        let list = self.pulls.here(editor)?;
        Some(list.view(&self.reviews, room(editor), SystemTime::now()))
    }

    /// Draws the list of the active tab over its window, and its keys,
    /// and hides the editor's cursor.
    pub(crate) fn render_pull_list(
        &self,
        editor: &EditorState,
        grid: &mut CellGrid,
        theme: &UiTheme,
    ) {
        if let Some(view) = self.pull_list_view(editor) {
            grid.set_cursor(None, grid.cursor_shape());
            render_pull_list(&view, chat_area(editor), grid, theme);
            render_key_bar(&self.pulls.hints, bar_area(editor), grid, theme);
        }
    }

    /// A left click at `at` in the list: it selects a card or a filter.
    /// Returns whether the click was in the list.
    pub(crate) fn pull_list_click(&mut self, editor: &EditorState, at: (u16, u16)) -> bool {
        let area = chat_area(editor);
        let Some(view) = self.pull_list_view(editor) else {
            return false;
        };
        let hit = hit_test_pull_list(&view, area, at);
        let room = room(editor);
        if let Some(list) = self.pulls.here_mut(editor) {
            match hit {
                Some(PullListHit::Card(card)) => list.select(room, |_, _| card),
                Some(PullListHit::Filter(i)) => list.set_filter(Filter::ORDER[i], room),
                None => {}
            }
        }
        crate::rect_contains(area, at.0, at.1)
    }

    /// Reads the keys shown under the list from the user's `[keymaps]`.
    pub(crate) fn sync_pull_hints(&mut self, editor: &EditorState, registry: &KeymapRegistry) {
        if self.pulls.here(editor).is_some() {
            let hint = |(id, does): &(&str, &'static str)| {
                let key = keys_of(registry, PULLS_FILETYPE, KEYS, &[id]).pop();
                key.map(|key| (key, *does))
            };
            self.pulls.hints = HINTS.iter().filter_map(hint).collect();
        }
    }
}

impl Externals {
    /// Asks `plugin` for the pull requests of the project of the list.
    pub(crate) fn list_pulls(&mut self, plugin: &str, params: PullRequestListParams) {
        self.host.list_pulls(plugin, params);
    }
}
