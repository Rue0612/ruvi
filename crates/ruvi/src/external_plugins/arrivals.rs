//! What a plugin sends when its work is done (a review and the map of it)
//! opens in tabs of its own without taking the user there (decision 0047):
//! they may be typing, and they go to it when they want.

use ruvi_core::editor::{EditorState, TabId};
use ruvi_core::flow::{FlowSession, FlowTarget};
use ruvi_protocols::jsonrpc::{ResponseError, error_codes};
use ruvi_protocols::plugin::{
    ReviewFocusParams, ReviewProposeParams, ReviewProposeResult, ReviewPullRequestPlan,
    ReviewUpdateParams, methods,
};
use ruvi_protocols::plugin_host::HostCall;

use serde_json::Value;

use super::host_ui::{CallScope, PluginUi};
use super::map_tab::{self, MapTab};
use super::review::PluginReviews;
use super::review_destination::{
    DeferredReviewCall, DeferredReviewKind, DestinationFound, ReviewReply,
};
use super::review_pull::EarlierLookup;
use super::roots::Root;
use super::take_params;
use super::to_value;

/// Told when the review on screen changed because the user's files did.
const UPDATED: &str = "Your files changed, so this review was updated";

impl PluginUi {
    /// Intercepts `review/propose` and `review/update` so a cold destination
    /// cache miss on `continues` defers the RPC response until the background
    /// probe finishes instead of blocking `externals_tick`.
    pub(super) fn serve_or_defer_review(
        &mut self,
        mut call: HostCall,
        editor: &mut EditorState,
        scope: &CallScope,
    ) -> Option<HostCall> {
        match call.method.as_str() {
            methods::REVIEW_PROPOSE => {
                let params: ReviewProposeParams =
                    match take_params(std::mem::take(&mut call.params)) {
                        Ok(params) => params,
                        Err(err) => {
                            call.respond(Err(err));
                            return None;
                        }
                    };
                let roots = self.review_roots(&call.plugin, params.list.is_some(), scope);
                if let EarlierLookup::Pending(root) =
                    self.reviews
                        .earlier_lookup(&call.plugin, &roots, params.pull_request.as_ref())
                {
                    let plugin = call.plugin.clone();
                    self.deferred_reviews.push(DeferredReviewCall {
                        plugin,
                        reply: ReviewReply::Host(call),
                        kind: DeferredReviewKind::Propose(params),
                        roots,
                        root,
                    });
                    return None;
                }
                let result = self
                    .propose_review(&call.plugin, &params, editor, &roots)
                    .map(|result| to_value(&result));
                call.respond(result);
                None
            }
            methods::REVIEW_UPDATE => {
                let params: ReviewUpdateParams = match take_params(std::mem::take(&mut call.params))
                {
                    Ok(params) => params,
                    Err(err) => {
                        call.respond(Err(err));
                        return None;
                    }
                };
                let is_list = self.reviews.is_list(params.review.0);
                let roots = self.review_roots(&call.plugin, is_list, scope);
                if let Some(root) = self.pending_update_root(&call.plugin, &params, &roots) {
                    let plugin = call.plugin.clone();
                    self.deferred_reviews.push(DeferredReviewCall {
                        plugin,
                        reply: ReviewReply::Host(call),
                        kind: DeferredReviewKind::Update(params),
                        roots,
                        root,
                    });
                    return None;
                }
                let result = self
                    .update_review(&call.plugin, &params, editor, &roots)
                    .map(|()| Value::Null);
                call.respond(result);
                None
            }
            _ => Some(call),
        }
    }

    /// Returns the canonical root key when `review/update` must wait on a cold
    /// destination probe before validating `continues`.
    pub(super) fn pending_update_root(
        &mut self,
        plugin: &str,
        params: &ReviewUpdateParams,
        roots: &[Root],
    ) -> Option<std::path::PathBuf> {
        let id = params.review.0;
        let own = self
            .reviews
            .store()
            .sessions()
            .iter()
            .find(|s| s.id == id && s.plugin == plugin)?;
        if own.list.is_some() && params.pull_request.is_some() {
            return None;
        }
        let kept = self
            .reviews
            .plans
            .get(&id)
            .map(|kept| ReviewPullRequestPlan {
                direct: false,
                ..kept.clone()
            });
        let plan = params.pull_request.clone().or(kept);
        match self.reviews.earlier_lookup(plugin, roots, plan.as_ref()) {
            EarlierLookup::Pending(root) => Some(root),
            EarlierLookup::Ready(_) => None,
        }
    }

    /// Applies a completed background destination probe: updates the cache,
    /// resumes any deferred `review/propose` or `review/update` RPCs for that
    /// canonical root, and marks any matching pending finish ready to resume.
    pub(crate) fn destination_found(&mut self, found: DestinationFound, editor: &mut EditorState) {
        let root = found.root.clone();
        self.reviews.destinations.complete(found);
        let mut ready = Vec::new();
        let mut remaining = Vec::new();
        for item in self.deferred_reviews.drain(..) {
            if item.root == root {
                ready.push(item);
            } else {
                remaining.push(item);
            }
        }
        self.deferred_reviews = remaining;
        for item in ready {
            let result = match item.kind {
                DeferredReviewKind::Propose(params) => self
                    .propose_review(&item.plugin, &params, editor, &item.roots)
                    .map(|res| to_value(&res)),
                DeferredReviewKind::Update(params) => self
                    .update_review(&item.plugin, &params, editor, &item.roots)
                    .map(|()| Value::Null),
            };
            item.reply.respond(result);
        }
    }

    /// Cancels deferred review RPCs owned by `plugin` when it stops.
    pub(super) fn drop_deferred_reviews(&mut self, plugin: &str) {
        let mut kept = Vec::new();
        for item in self.deferred_reviews.drain(..) {
            if item.plugin == plugin {
                item.reply.respond(Err(ResponseError::new(
                    error_codes::REQUEST_CANCELLED,
                    "plugin stopped",
                )));
            } else {
                kept.push(item);
            }
        }
        self.deferred_reviews = kept;
    }

    /// Answers `method`, one of the `review/` ones.
    pub(super) fn serve_review(
        &mut self,
        plugin: &str,
        method: &str,
        params: Value,
        editor: &mut EditorState,
        scope: &CallScope,
    ) -> Result<Value, ResponseError> {
        match method {
            methods::REVIEW_PROPOSE => {
                let params: ReviewProposeParams = take_params(params)?;
                let roots = self.review_roots(plugin, params.list.is_some(), scope);
                let result = self.propose_review(plugin, &params, editor, &roots)?;
                return Ok(to_value(&result));
            }
            methods::REVIEW_UPDATE => {
                let params: ReviewUpdateParams = take_params(params)?;
                let is_list = self.reviews.is_list(params.review.0);
                let roots = self.review_roots(plugin, is_list, scope);
                self.update_review(plugin, &params, editor, &roots)?;
            }
            _ => self.focus_review(plugin, &take_params(params)?, editor)?,
        }
        Ok(Value::Null)
    }

    /// The folders whose files a review of `plugin` may change. A list of
    /// texts is only for the plugin's own files (decision 0118).
    fn review_roots(&self, plugin: &str, is_list: bool, scope: &CallScope) -> Vec<Root> {
        if is_list {
            return vec![scope.data_dir.clone()];
        }
        self.allowed_roots(plugin, scope)
    }

    /// Serves `review/propose`: the review opens behind the current tab, and
    /// a message says so.
    pub(super) fn propose_review(
        &mut self,
        plugin: &str,
        params: &ReviewProposeParams,
        editor: &mut EditorState,
        roots: &[Root],
    ) -> Result<ReviewProposeResult, ResponseError> {
        let reviews = &mut self.reviews;
        let result = editor.in_background(|e| reviews.propose(plugin, params, e, roots))?;
        let title = reviews.store().sessions().iter();
        let title = title.filter(|s| s.id == result.review.0).map(|s| &s.title);
        self.announce = title
            .map(|title| format!("Review ready in another tab: {title}"))
            .next();
        self.arrived = self.announce.clone().map(|said| (result.review.0, said));
        Ok(result)
    }

    /// Serves `review/update`: the review changes where it is, and a message
    /// says so to a user who is looking at it.
    pub(super) fn update_review(
        &mut self,
        plugin: &str,
        params: &ReviewUpdateParams,
        editor: &mut EditorState,
        roots: &[Root],
    ) -> Result<(), ResponseError> {
        let reviews = &mut self.reviews;
        editor.in_background(|e| reviews.update(plugin, params, e, roots))?;
        if !params.changes.is_empty() && self.is_viewing(params.review.0, editor) {
            self.announce = Some(UPDATED.to_owned());
        }
        Ok(())
    }

    /// Serves `review/focus`, which a plugin calls when the user opens the
    /// review. Finishing it comes back to where they were. A walkthrough
    /// that opens as a map shows its map.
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
            && let Some(map) = self.maps.opened_by(id)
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

    /// Whether `shown`, the message on screen, says that a review is ready in
    /// another tab while the user is looking at that review.
    pub(crate) fn is_seen(&self, shown: Option<&str>, editor: &EditorState) -> bool {
        let arrived = self.arrived.as_ref();
        arrived
            .is_some_and(|(id, said)| shown == Some(said.as_str()) && self.is_viewing(*id, editor))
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
    /// The map tab that opening review `review` shows.
    pub(super) fn opened_by(&self, review: u64) -> Option<TabId> {
        let mut tabs = self.tabs.iter();
        tabs.find(|t| t.opens == Some(review)).map(|t| t.tab)
    }
}
