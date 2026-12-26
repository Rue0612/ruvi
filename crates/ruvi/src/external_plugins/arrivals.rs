//! What a plugin sends when its work is done (a review and the map of it)
//! opens in tabs of its own without taking the user there (decision 0047):
//! they may be typing, and they go to it when they want.

use std::path::PathBuf;

use ruvi_core::editor::{EditorState, TabId};
use ruvi_core::flow::{FlowSession, FlowTarget};
use ruvi_protocols::jsonrpc::ResponseError;
use ruvi_protocols::plugin::{
    ReviewFocusParams, ReviewProposeParams, ReviewProposeResult, ReviewUpdateParams, methods,
};

use serde_json::Value;

use super::host_ui::{PluginUi, take_params};
use super::map_tab::{self, MapTab};
use super::review::PluginReviews;
use super::to_value;

/// Told when the review on screen changed because the user's files did.
const UPDATED: &str = "Your files changed, so this review was updated";

impl PluginUi {
    /// Answers `method`, one of the `review/` ones.
    pub(super) fn serve_review(
        &mut self,
        plugin: &str,
        method: &str,
        params: Value,
        editor: &mut EditorState,
        roots: &[PathBuf],
    ) -> Result<Value, ResponseError> {
        match method {
            methods::REVIEW_PROPOSE => {
                let params = take_params(params)?;
                let result = self.propose_review(plugin, &params, editor, roots)?;
                return Ok(to_value(&result));
            }
            methods::REVIEW_UPDATE => {
                self.update_review(plugin, &take_params(params)?, editor, roots)?;
            }
            _ => self.focus_review(plugin, &take_params(params)?, editor)?,
        }
        Ok(Value::Null)
    }

    /// Serves `review/propose`: the review opens behind the current tab, and
    /// a message says so.
    pub(super) fn propose_review(
        &mut self,
        plugin: &str,
        params: &ReviewProposeParams,
        editor: &mut EditorState,
        roots: &[PathBuf],
    ) -> Result<ReviewProposeResult, ResponseError> {
        let reviews = &mut self.reviews;
        let result = editor.in_background(|e| reviews.propose(plugin, params, e, roots))?;
        let title = reviews.store().sessions().iter();
        let title = title.filter(|s| s.id == result.review.0).map(|s| &s.title);
        self.announce = title
            .map(|title| format!("Review ready in another tab: {title}"))
            .next();
        Ok(result)
    }

    /// Serves `review/update`: the review changes where it is, and a message
    /// says so to a user who is looking at it.
    pub(super) fn update_review(
        &mut self,
        plugin: &str,
        params: &ReviewUpdateParams,
        editor: &mut EditorState,
        roots: &[PathBuf],
    ) -> Result<(), ResponseError> {
        let reviews = &mut self.reviews;
        editor.in_background(|e| reviews.update(plugin, params, e, roots))?;
        if self.is_viewing(params.review.0, editor) {
            self.announce = Some(UPDATED.to_owned());
        }
        Ok(())
    }

    /// Serves `review/focus`, which a plugin calls when the user opens the
    /// review. Finishing it comes back to where they were. The first time,
    /// a walkthrough that opens as a map shows its map.
    pub(super) fn focus_review(
        &mut self,
        plugin: &str,
        params: &ReviewFocusParams,
        editor: &mut EditorState,
    ) -> Result<(), ResponseError> {
        let from = editor.active_tab_id();
        let from_map = self.in_map_tab(editor);
        self.reviews.focus(plugin, params, editor)?;
        let id = params.review.0;
        if !from_map {
            self.reviews.return_to(id, from);
        }
        if params.file.is_none()
            && params.hunk.is_none()
            && let Some(map) = self.maps.take_waiting(id)
        {
            let _ = editor.switch_tab(map);
        }
        Ok(())
    }

    /// Whether the user is looking at review `id`: in its tab, or in a map
    /// of it.
    pub(super) fn is_viewing(&self, id: u64, editor: &EditorState) -> bool {
        let here = editor.active_tab_id();
        let flow = self.maps.flow_in(here);
        let mut flows = self.flows.sessions().iter();
        self.reviews.tab_of(id) == Some(here)
            || flows.any(|s| Some(s.id) == flow && review_of(s) == Some(id))
    }

    /// The message about what arrived, once.
    pub(crate) fn take_announcement(&mut self) -> Option<String> {
        self.announce.take()
    }
}

/// The review a flow points into: the one its first review target names.
pub(super) fn review_of(session: &FlowSession) -> Option<u64> {
    session.nodes.iter().find_map(|n| match n.target {
        FlowTarget::Review { review, .. } => Some(review),
        _ => None,
    })
}

/// Opens the map tab of `session`; the map of a review opens behind.
pub(super) fn open_map(
    editor: &mut EditorState,
    session: &FlowSession,
    reviews: &PluginReviews,
) -> MapTab {
    if review_of(session).is_some() {
        editor.in_background(|e| map_tab::open_tab(e, session, reviews))
    } else {
        map_tab::open_tab(editor, session, reviews)
    }
}

impl map_tab::MapTabs {
    /// The map tab of review `review` that the user was not taken to yet,
    /// once.
    fn take_waiting(&mut self, review: u64) -> Option<TabId> {
        let mut tabs = self.tabs.iter_mut();
        let tab = tabs.find(|t| t.waiting == Some(review))?;
        tab.waiting = None;
        Some(tab.tab)
    }
}
