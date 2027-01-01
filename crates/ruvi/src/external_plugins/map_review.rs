//! Answering a review from its map (decision 0061): `y` accepts the changes
//! of the node whose code shows and goes to the next one that waits, `n`
//! rejects them with a reason, and after the last answer Ruvi asks whether
//! to apply. A yes counts only for code that was on the screen.

use std::time::Instant;

use ruvi_core::editor::{EditorState, TabId};
use ruvi_core::flow::map::MapLayout;
use ruvi_core::flow::{FlowNodeState, FlowPaths, FlowSession};
use ruvi_core::review::{HunkDecision, clean_reason};
use ruvi_modal::keymap_spec::{DefaultBinding, MAP_CONTEXT, MAP_FILETYPE};
use ruvi_modal::{Action, KeymapRegistry};
use ruvi_tui::ui::review::{MapCodeBar, render_map_code_bar};
use ruvi_tui::ui::{CellGrid, UiTheme};

use super::arrivals::review_of;
use super::flow::PluginFlows;
use super::host_ui::PluginUi;
use super::key_hints::keys_of;
use super::map_cards::{CardKeys, is_cards};
use super::map_code;
use super::map_marks::Shown;
use super::map_owners::{Asked, Asking, HunkKey, rest_nodes};
use super::map_tab::{MapTab, bar_area};
use super::map_whole::bar_keys;
use super::pull_read::{ONLY_READ, nodes_of};
use super::review::PluginReviews;
use super::review_actions::{
    ACCEPT_HUNK, FINISH, QUIT, REJECT_HUNK, REJECT_HUNK_BECAUSE, ReviewCommand, SET_TITLE,
    TOGGLE_VIEW,
};
use super::review_reasons::{NEEDS_REASON, REJECT_HUNK_PREFILL};

/// Keys of the map tab that answer the node whose code shows.
pub(crate) const KEYS: &[DefaultBinding] = &[
    DefaultBinding {
        context: MAP_CONTEXT,
        keys: "y",
        action: ACCEPT_HUNK,
        desc: "Yes: accept these changes",
    },
    DefaultBinding {
        context: MAP_CONTEXT,
        keys: "n",
        action: REJECT_HUNK,
        desc: "No: reject these changes, with a reason",
    },
];

/// What `<CR>` does on the map's first box, and on the others.
const STARTS: &str = "start the review";
const STARTS_READING: &str = "start reading";
const OPENS: &str = "open";

/// Told when a node is answered before its code shows.
pub(super) const SHOW_CODE_FIRST: &str = "Open the code first: <CR> shows it";
/// Told when part of the change was not on the screen; it is now.
const MORE_TO_READ: &str = "There is more of this change: read it, then answer again";
/// Told when the whole change has only just come up.
const JUST_SHOWN: &str = "This only just came up: read it, then answer again";
/// Told when a command works only in the review's own tab.
const ONLY_IN_REVIEW_TAB: &str = "Only in the review's own tab (<leader>htm on the map)";

/// Whether `action` answers a node of a review.
pub(super) fn is_answer(action: &Action) -> bool {
    matches!(action, Action::Custom(id) if KEYS.iter().any(|k| k.action == id.as_str()))
}

/// What the keys that answer do, in a review and to code that is only read.
const ACCEPTS: &str = "accept";
const REJECTS: &str = "reject";
const LOOKS_GOOD: &str = "looks good";
const NEEDS_CHANGE: &str = "needs a change";

/// `keys`, of [`answer_keys`], for code that is only read.
pub(super) fn reading_keys(keys: &[(String, &'static str)]) -> Vec<(String, &'static str)> {
    let does = |does: &'static str| match does {
        ACCEPTS => LOOKS_GOOD,
        REJECTS => NEEDS_CHANGE,
        other => other,
    };
    keys.iter().map(|(key, d)| (key.clone(), does(d))).collect()
}

/// The user's keys that answer a node, and what they do.
pub(super) fn answer_keys(registry: &KeymapRegistry) -> Vec<(String, &'static str)> {
    let answers = [(ACCEPT_HUNK, ACCEPTS), (REJECT_HUNK, REJECTS)];
    let key = |id| keys_of(registry, MAP_FILETYPE, KEYS, &[id]).pop();
    let shown = answers.into_iter();
    shown
        .filter_map(|(id, does)| Some((key(id)?, does)))
        .collect()
}

/// Draws the bar under the map of a review: the selected node, the answers
/// so far, the key that opens the node or, on the first one, starts, and
/// what the plugin can do with the whole map.
pub(super) fn render_map_bar(
    (session, map): (&FlowSession, &MapLayout),
    keys: &CardKeys,
    reviews: &PluginReviews,
    editor: &EditorState,
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    let Some(selected) = map.selected() else {
        return;
    };
    let is_first = session.nodes.first().is_some_and(|n| n.id == selected.id);
    let review = review_of(session);
    let does = match (is_first, review) {
        (false, _) => OPENS,
        (true, Some(id)) if reviews.is_read_only(id) => STARTS_READING,
        (true, _) => STARTS,
    };
    let mut shown = vec![(keys.enter.clone(), does)];
    let look = review.and_then(|id| reviews.other_look(id, session));
    shown.extend(look.map(|does| (keys.look.clone(), does)));
    shown.extend(bar_keys(session, &keys.kept));
    shown.retain(|(key, _)| !key.is_empty());
    // A step stands for all its places: the bar names the selected one.
    let mut nodes = session.nodes.iter();
    let node = nodes.find(|node| session.paths.is_some() && node.id == selected.id);
    let bar = MapCodeBar {
        node: node.map_or(&selected.title, |node| &node.title),
        file: None,
        counts: review.map_or((0, 0, 0), |id| map_code::tally(id, reviews)),
        keys: &shown,
    };
    render_map_code_bar(bar, bar_area(editor), grid, theme);
}

/// What a map of a review gets from Ruvi.
enum Rest {
    /// All of a map of Ruvi's own.
    Own((Vec<FlowNodeState>, Option<FlowPaths>)),
    /// What the plugin left out of its map.
    Plugin(Vec<FlowNodeState>),
}

/// Closes the map of each review that ended, and gives each other one the
/// nodes for what its plugin left out. Returns whether anything changed.
pub(super) fn sync_nodes(flows: &mut PluginFlows, reviews: &PluginReviews) -> bool {
    let of_reviews = flows.sessions().iter().filter(|s| !is_cards(s));
    let of_reviews: Vec<_> = of_reviews
        .filter_map(|s| {
            let id = review_of(s)?;
            let review = reviews.store().sessions().iter().find(|r| r.id == id);
            let rest = review.map(|review| {
                let own = nodes_of(review, reviews);
                own.map_or_else(|| Rest::Plugin(rest_nodes(s, review)), Rest::Own)
            });
            Some((s.id, rest))
        })
        .collect();
    let mut changed = false;
    for (flow, rest) in of_reviews {
        let session = flows.session_mut(flow);
        match (rest, session) {
            (Some(Rest::Own((nodes, paths))), Some(session)) => {
                changed |= session.set_host_paths(nodes, paths);
            }
            (Some(Rest::Plugin(nodes)), Some(session)) => {
                changed |= session.set_host_nodes(nodes);
                changed |= session.lay_told();
            }
            _ => {
                flows.close_from_user(flow);
                changed = true;
            }
        }
    }
    changed
}

/// Goes to `back` after the review of the map on screen ended.
pub(super) fn leave_ended_map(back: Option<TabId>, editor: &mut EditorState) {
    if let Some(back) = back.filter(|tab| editor.tab_order().contains(tab)) {
        let _ = editor.switch_tab(back);
    }
}

impl PluginUi {
    /// Opens and closes the map tabs with their flows (decision 0031).
    /// Returns whether the screen changed.
    pub(super) fn sync_maps(&mut self, editor: &mut EditorState) -> bool {
        self.choose_looks();
        let synced = self
            .maps
            .sync(&mut self.flows, &self.reviews, &mut self.manifests, editor);
        let dropped = self.drop_readings_without_map();
        self.evict_unused_manifests();
        self.maps.follow_plugins(&mut self.flows, editor) || synced || dropped
    }

    /// The review whose map is the active tab.
    pub(super) fn review_of_map(&self, editor: &EditorState) -> Option<u64> {
        let flow = self.maps.flow_in(editor.active_tab_id())?;
        let session = self.flows.sessions().iter().find(|s| s.id == flow)?;
        (!is_cards(session)).then(|| review_of(session)).flatten()
    }

    /// The tab to go to once review `id` ends, when the user is in its map.
    pub(super) fn back_from_map(&self, id: u64, editor: &EditorState) -> Option<TabId> {
        (self.review_of_map(editor) == Some(id))
            .then(|| self.reviews.came_from(id))
            .flatten()
    }

    /// Runs review command `id` in the map of review `review`.
    pub(super) fn map_review_command(
        &mut self,
        (id, args): (&str, &str),
        review: u64,
        editor: &mut EditorState,
    ) -> ReviewCommand {
        if let Some(refused) = self.refuse_while_sent(review) {
            return refused;
        }
        let is_read = self.reviews.is_read_only(review);
        match id {
            FINISH => return self.ask_or_finish(review, editor, false),
            TOGGLE_VIEW => {
                return ReviewCommand::Done(self.switch_look(review, editor));
            }
            QUIT if is_read => return ReviewCommand::Done(self.quit_reading(review, editor)),
            ACCEPT_HUNK | REJECT_HUNK | REJECT_HUNK_BECAUSE => {}
            _ if is_read => return ReviewCommand::Done(Some(ONLY_READ.to_owned())),
            SET_TITLE => return self.title_review(review, args, editor),
            QUIT => {
                self.cancel_review(review, editor);
                return ReviewCommand::Done(None);
            }
            _ => return ReviewCommand::Done(Some(ONLY_IN_REVIEW_TAB.to_owned())),
        }
        // The user's last edits count too, and change what was read.
        let _ = self.sync_reviews(editor);
        let _ = self.sync_maps(editor);
        if self.maps.code_in(editor.active_tab_id()).is_none() {
            return ReviewCommand::Done(Some(SHOW_CODE_FIRST.to_owned()));
        }
        let refused = match id {
            ACCEPT_HUNK => self.accept_node(editor, Instant::now()),
            REJECT_HUNK_BECAUSE => self.reject_node(editor, args),
            _ => {
                return ReviewCommand::AskReason {
                    prefill: REJECT_HUNK_PREFILL,
                };
            }
        };
        if refused.is_some() {
            return ReviewCommand::Done(refused.map(str::to_owned));
        }
        if self.show_next_waiting(editor) {
            return ReviewCommand::Done(None);
        }
        self.ask_or_finish(review, editor, true)
    }

    /// `y`: accepts what the node whose code shows asks about. A hunk that
    /// other nodes ask about too waits for their yes. Returns what to say
    /// when the yes doesn't count yet.
    fn accept_node(&mut self, editor: &mut EditorState, now: Instant) -> Option<&'static str> {
        let delay = self.chats.options.question_delay;
        let here = editor.active_tab_id();
        let Some(MapTab {
            code: Some(code),
            answered,
            read,
            flow,
            ..
        }) = self.maps.tabs.iter_mut().find(|t| t.tab == here)
        else {
            return Some(SHOW_CODE_FIRST);
        };
        let flow = self.flows.sessions().iter().find(|s| s.id == *flow);
        let (Some(flow), Some(review)) = (flow, self.reviews.store.get_mut(code.review)) else {
            return Some(SHOW_CODE_FIRST);
        };
        let asking = Asking {
            flow,
            review,
            answered,
        };
        let (index, mut asked) = asking.asked(&code.node)?;
        let file = &review.files[index];
        asked.retain(|a| file.hunks[a.hunk].decision != HunkDecision::Accepted);
        if asked.is_empty() {
            return None;
        }
        let read = read.get_mut();
        if let Some(missing) = read.missing(editor, code, file, &asked) {
            if let Some(shown) = Shown::new(flow, review, index, &code.node) {
                code.scroll_to(editor, shown, missing);
            }
            return Some(MORE_TO_READ);
        }
        if read
            .whole
            .is_none_or(|since| now.duration_since(since) < delay)
        {
            return Some(JUST_SHOWN);
        }
        for a in &asked {
            let key = HunkKey::of(index, file, a.hunk);
            answered.insert((code.node.clone(), key));
        }
        let asking = Asking {
            flow,
            review,
            answered,
        };
        let agreed = asked.iter().map(|a| a.hunk);
        let agreed: Vec<_> = agreed.filter(|h| asking.is_agreed(index, *h)).collect();
        for hunk in agreed {
            review.files[index].decide(hunk, HunkDecision::Accepted, None);
        }
        None
    }

    /// `:reviewrejecthunk {reason}`: rejects every hunk the node whose code
    /// shows is about. Returns what to say when it can't.
    fn reject_node(&mut self, editor: &EditorState, typed: &str) -> Option<&'static str> {
        let Some(reason) = clean_reason(typed) else {
            return Some(NEEDS_REASON);
        };
        let (review, index, asked) = self.asked_here(editor)?;
        let session = self.reviews.store.get_mut(review)?;
        for a in asked {
            session.files[index].decide(a.hunk, HunkDecision::Rejected, Some(reason.clone()));
        }
        None
    }

    /// What the node whose code shows asks about: the review, the file's
    /// index there, and the hunks.
    fn asked_here(&self, editor: &EditorState) -> Option<(u64, usize, Vec<Asked>)> {
        let here = editor.active_tab_id();
        let tab = self.maps.tabs.iter().find(|t| t.tab == here)?;
        let code = tab.code.as_ref()?;
        let (index, asked) = self.asking(tab, code.review)?.asked(&code.node)?;
        Some((code.review, index, asked))
    }

    fn asking<'a>(&'a self, tab: &'a MapTab, review: u64) -> Option<Asking<'a>> {
        let mut reviews = self.reviews.store().sessions().iter();
        Some(Asking {
            flow: self.flows.sessions().iter().find(|s| s.id == tab.flow)?,
            review: reviews.find(|r| r.id == review)?,
            answered: &tab.answered,
        })
    }

    /// Shows the code of the next node that waits for an answer. Returns
    /// whether there is one.
    fn show_next_waiting(&mut self, editor: &mut EditorState) -> bool {
        let here = editor.active_tab_id();
        let next = self.maps.tabs.iter().find(|t| t.tab == here).and_then(|t| {
            let code = t.code.as_ref()?;
            self.asking(t, code.review)?.next_waiting(&code.node)
        });
        next.is_some_and(|id| self.show_node(&id, editor))
    }

    /// `<CR>` on the first box of a review's map: goes to the first node that
    /// waits for an answer. Returns whether it did.
    pub(super) fn start_review(&mut self, selected: &str, editor: &mut EditorState) -> bool {
        let here = editor.active_tab_id();
        let Some(review) = self.review_of_map(editor) else {
            return false;
        };
        let next = self.maps.tabs.iter().find(|t| t.tab == here).and_then(|t| {
            let asking = self.asking(t, review)?;
            let first = asking.flow.nodes.first()?;
            (first.id == selected).then(|| asking.next_waiting(selected))?
        });
        next.is_some_and(|id| self.show_node(&id, editor))
    }

    fn show_node(&mut self, id: &str, editor: &mut EditorState) -> bool {
        let Some((flow, view)) = self.maps.view_mut(editor.active_tab_id()) else {
            return false;
        };
        let session = self.flows.session_mut(flow);
        let _ = session.is_some_and(|s| view.go_to(s, id));
        self.maps.show_code(&self.flows, &self.reviews, editor)
    }

    /// Notes at `now` that a frame drew the code of the active map tab with
    /// nothing over it.
    pub(crate) fn note_code_shown(&self, editor: &EditorState, now: Instant) {
        let here = editor.active_tab_id();
        let tab = self.maps.tabs.iter().find(|t| t.tab == here);
        let Some((tab, code)) = tab.and_then(|t| Some((t, t.code.as_ref()?))) else {
            return;
        };
        if editor.active_window_id() != tab.win {
            return;
        }
        let mut read = tab.read.borrow_mut();
        read.note(editor, code);
        let asking = self.asking(tab, code.review);
        let shown = asking.is_some_and(|asking| {
            asking.asked(&code.node).is_some_and(|(index, asked)| {
                let file = &asking.review.files[index];
                read.missing(editor, code, file, &asked).is_none()
            })
        });
        read.whole = shown.then(|| read.whole.unwrap_or(now));
    }
}

#[cfg(test)]
#[path = "map_review_tests.rs"]
mod tests;
