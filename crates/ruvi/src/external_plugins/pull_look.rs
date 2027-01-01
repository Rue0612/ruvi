//! The two looks of the map of an explained pull request (decision 0093): its
//! steps, and its files by folder. The answers are about the changes, so they
//! are the same in both.

use ruvi_core::editor::EditorState;
use ruvi_core::flow::map::{GROUP_ID_PREFIX, MapView};

use super::host_ui::PluginUi;
use super::map_owners::file_of;
use super::pull_nodes::map_of;
use super::pull_read::PullReading;
use super::pull_steps::Explained;
use super::review::PluginReviews;

/// Told when a map has only one look.
const ONE_LOOK: &str = "Nobody explained it in steps: its files show by folder";
/// What the key that switches does, for the bar.
const TO_FOLDERS: &str = "see it by folder";
const TO_STEPS: &str = "see the steps";

impl PullReading {
    /// The steps that the map shows; none when it shows the folders.
    pub(super) fn steps(&self) -> Option<&Explained> {
        self.explained.as_ref().filter(|_| !self.by_folder)
    }
}

impl PluginReviews {
    /// What the key that switches the look of the map of review `id` does,
    /// when it has two.
    pub(super) fn other_look(&self, id: u64) -> Option<&'static str> {
        let reading = self.reading(id)?;
        reading.explained.as_ref()?;
        Some(if reading.by_folder {
            TO_STEPS
        } else {
            TO_FOLDERS
        })
    }
}

impl PluginUi {
    /// Shows the map of read review `id`, in the active tab, in its other
    /// look, at the same file. Returns what to say when there is none.
    pub(super) fn switch_look(&mut self, id: u64, editor: &mut EditorState) -> Option<String> {
        if self.reviews.other_look(id).is_none() {
            return Some(ONE_LOOK.to_owned());
        }
        let here = editor.active_tab_id();
        let (flow, view) = self.maps.view_mut(here)?;
        let selected = view.selected.clone();
        let reviews = self.reviews.store().sessions();
        let review = reviews.iter().find(|s| s.id == id)?;
        let session = self.flows.session_mut(flow)?;
        let node = session.nodes.iter();
        let node = node.clone().find(|n| Some(&n.id) == selected.as_ref());
        let file = node.and_then(|node| file_of(node, review));

        self.reviews.readings.switch(id);
        let reading = self.reviews.reading(id)?;
        let reviews = self.reviews.store().sessions();
        let review = reviews.iter().find(|s| s.id == id)?;
        // The first box is made once, when the map opens.
        session.nodes.splice(..1, map_of(review, reading).nodes);
        session.active_filter = None;
        let _ = super::map_review::sync_nodes(&mut self.flows, &self.reviews);

        let is_coding = self.maps.code_in(here).is_some();
        let (_, view) = self.maps.view_mut(here)?;
        let session = self.flows.session_mut(flow)?;
        *view = MapView {
            folders: view.folders,
            ..MapView::opening(session)
        };
        let same = session.nodes.iter();
        let same = same
            .clone()
            .find(|n| file.is_some() && file_of(n, review) == file);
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
