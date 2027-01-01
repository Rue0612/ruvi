//! The two looks of the map of a review whose steps were told (decisions 0093
//! and 0160): the steps, and the groups, by folder. The answers are about the changes, so they
//! are the same in both.

use ruvi_core::editor::EditorState;
use ruvi_core::flow::map::{GROUP_ID_PREFIX, MapView};
use ruvi_core::flow::{FlowLook, FlowSession};

use super::host_ui::PluginUi;
use super::map_owners::file_of;
use super::pull_nodes::map_of;
use super::pull_read::PullReading;
use super::pull_steps::Explained;
use super::review::PluginReviews;

/// Told when a map has only one look.
const ONE_LOOK: &str = "Nobody told it in steps: it has only this look";
/// What the key that switches does, for the bar.
const TO_FOLDERS: &str = "see it by folder";
const TO_GROUPS: &str = "see it in groups";
const TO_STEPS: &str = "see the steps";

impl PullReading {
    /// The steps that the map shows; none when it shows the folders.
    pub(super) fn steps(&self) -> Option<&Explained> {
        self.explained.as_ref().filter(|_| !self.by_folder)
    }
}

impl PluginReviews {
    /// What the key that switches the look of `session`, the map of review
    /// `id`, does, when it has two.
    pub(super) fn other_look(&self, id: u64, session: &FlowSession) -> Option<&'static str> {
        let (in_steps, others) = if let Some(reading) = self.reading(id) {
            let told = reading.explained.as_ref();
            (told.map(|_| !reading.by_folder), TO_FOLDERS)
        } else {
            let is_steps = session.look == FlowLook::Steps;
            (session.has_told().then_some(is_steps), TO_GROUPS)
        };
        Some(if in_steps? { others } else { TO_STEPS })
    }
}

impl PluginUi {
    /// Gives each map of a review whose plugin told steps the look that
    /// `review_map` says. One where the user already went somewhere stays as
    /// it is, so that nothing moves under them: the key switches it.
    pub(super) fn choose_looks(&mut self) {
        let wanted = if self.reviews.readings.by_folder() {
            FlowLook::Groups
        } else {
            FlowLook::Steps
        };
        let told = |s: &&FlowSession| s.look == FlowLook::Unset && s.has_told();
        let flows: Vec<u64> = (self.flows.sessions().iter().filter(told))
            .map(|s| s.id)
            .collect();
        for flow in flows {
            let Some(session) = self.flows.session_mut(flow) else {
                continue;
            };
            let tab = self.maps.tabs.iter_mut().find(|tab| tab.flow == flow);
            let is_moved = tab.as_ref().is_some_and(|tab| {
                let root = session.nodes.first().map(|node| &node.id);
                let on_first = tab.view.selected.is_none() || tab.view.selected.as_ref() == root;
                !on_first || tab.code.is_some() || !tab.answered.is_empty()
            });
            session.look = if is_moved { FlowLook::Groups } else { wanted };
            if session.lay_told()
                && let Some(tab) = tab
            {
                tab.view = MapView {
                    folders: tab.view.folders,
                    ..MapView::opening(session)
                };
            }
        }
    }

    /// Shows the map of review `id`, in the active tab, in its other look, at
    /// the same file. It answers nothing. Returns what to say when there is
    /// none.
    pub(super) fn switch_look(&mut self, id: u64, editor: &mut EditorState) -> Option<String> {
        let here = editor.active_tab_id();
        let (flow, view) = self.maps.view_mut(here)?;
        let selected = view.selected.clone();
        let reviews = self.reviews.store().sessions();
        let review = reviews.iter().find(|s| s.id == id)?;
        let session = self.flows.session_mut(flow)?;
        if self.reviews.other_look(id, session).is_none() {
            return Some(ONE_LOOK.to_owned());
        }
        let node = session.nodes.iter();
        let node = node.clone().find(|n| Some(&n.id) == selected.as_ref());
        let is_first = node.is_some_and(|node| session.nodes[0].id == node.id);
        let file = node.and_then(|node| file_of(node, review));

        if self.reviews.reading(id).is_some() {
            self.reviews.readings.switch(id);
            let reading = self.reviews.reading(id)?;
            let reviews = self.reviews.store().sessions();
            let review = reviews.iter().find(|s| s.id == id)?;
            // The first box is made once, when the map opens.
            session.nodes.splice(..1, map_of(review, reading).nodes);
        } else {
            session.look = if session.look == FlowLook::Steps {
                FlowLook::Groups
            } else {
                FlowLook::Steps
            };
            let by_folder = session.look == FlowLook::Groups;
            self.reviews.readings.keep_look(by_folder);
        }
        session.active_filter = None;
        let _ = super::map_review::sync_nodes(&mut self.flows, &self.reviews);

        let is_coding = self.maps.code_in(here).is_some();
        let (_, view) = self.maps.view_mut(here)?;
        let session = self.flows.session_mut(flow)?;
        let reviews = self.reviews.store().sessions();
        let review = reviews.iter().find(|s| s.id == id)?;
        *view = MapView {
            folders: view.folders,
            ..MapView::opening(session)
        };
        // The same change, or else the first one in the same file.
        let mut nodes = session.nodes.iter();
        let same = nodes.clone().find(|n| Some(&n.id) == selected.as_ref());
        let same = same.filter(|_| !is_first);
        let same = same.or_else(|| nodes.find(|n| file.is_some() && file_of(n, review) == file));
        let first = session.paths.as_ref().and_then(|p| p.paths.first());
        view.selected = same
            .map(|node| node.id.clone())
            .or_else(|| first.map(|path| format!("{GROUP_ID_PREFIX}{}", path.label)));
        if is_coding {
            self.maps
                .follow_selection(&self.flows, &self.reviews, editor);
        }
        None
    }
}

#[cfg(test)]
#[path = "pull_look_tests.rs"]
mod tests;
