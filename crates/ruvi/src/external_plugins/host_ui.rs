//! Serves the External Plugin API v1 calls that keep state next to the
//! editor (decision 0013): `ui/confirm`, `ui/flow/*`, `review/*`, `tab/open`
//! and `editor/open`, and sends their notifications (`ui/flow/action`,
//! `ui/flow/closed`, `review/resolved`) back to the plugins.
//!
//! The capability checks happen in the plugin host before a call gets here
//! (`plugin_method_access`); this module adds the path boundaries and the
//! per-plugin ownership checks.

use std::collections::BTreeSet;
use std::path::PathBuf;

use ruvi_core::editor::EditorState;
use ruvi_core::tab_context::TabContextMap;
use ruvi_protocols::jsonrpc::{ResponseError, error_codes};
use ruvi_protocols::plugin::{
    ChatAppendParams, ChatPendingParams, ChatPlaceParams, ChatUpdateParams, ChatWriteParams,
    EditorOpenParams, HomeCloseParams, HomeUpdateParams, OpenTarget, ReviewFocusParams, ReviewId,
    TabFocusParams, TabOpenParams, UiFlowCloseParams, UiFlowFocusParams, UiFlowOpenParams,
    UiFlowUpdateParams, UiInputOpenParams, UiInputRefParams, UiInputRestoreParams,
    UiInputStatusParams, UiPendingParams, ViewRef, methods,
};
use ruvi_protocols::plugin_host::HostCall;
use serde_json::Value;

use super::chat_tab::ChatTabs;
use super::confirm::ConfirmQueue;
use super::docked::Docked;
use super::flow::{FlowJumpTarget, FlowOutgoing, PluginFlows};
use super::home::{HOME_VIEW, HomeScreen};
use super::home_tab::HomeTabs;
use super::map_review::leave_ended_map;
use super::map_tab::MapTabs;
use super::review::{PluginReviews, ResolvedReview};
use super::roots::Root;
use super::{open, tabs, take_params, to_value};

/// Whether [`PluginUi::serve`] answers `method`.
pub(super) fn handles(method: &str) -> bool {
    matches!(
        method,
        methods::UI_CONFIRM
            | methods::UI_FLOW_OPEN
            | methods::UI_FLOW_UPDATE
            | methods::UI_FLOW_FOCUS
            | methods::UI_FLOW_CLOSE
            | methods::REVIEW_PROPOSE
            | methods::REVIEW_UPDATE
            | methods::REVIEW_FOCUS
            | methods::TAB_OPEN
            | methods::TAB_FOCUS
            | methods::BROWSER_OPEN
            | methods::EDITOR_OPEN
            | methods::UI_INPUT_OPEN
            | methods::UI_INPUT_CLOSE
            | methods::UI_INPUT_RESTORE
            | methods::UI_INPUT_STATUS
            | methods::HOME_UPDATE
            | methods::HOME_CLOSE
            | methods::CHAT_APPEND
            | methods::CHAT_WRITE
            | methods::CHAT_UPDATE
            | methods::CHAT_PENDING
            | methods::CHAT_PLACE
            | methods::UI_PENDING
    )
}

/// Where the plugin that made a call may reach on disk.
#[derive(Clone, Debug)]
pub(super) struct CallScope {
    /// The project root (the plugin's data directory without a project).
    pub(super) project_root: Root,
    /// The calling plugin's private data directory.
    pub(super) data_dir: Root,
    /// Whether the plugin has `project-read`, which opening a file needs.
    pub(super) reads_project: bool,
}

/// A notification for one plugin.
#[derive(Clone, Debug)]
pub(crate) struct Notice {
    pub(crate) plugin: String,
    pub(crate) method: &'static str,
    pub(crate) params: Value,
}

/// State behind the plugin dialogs, flows, reviews and plugin tabs.
#[derive(Debug, Default)]
pub struct PluginUi {
    /// Queued and active `ui/confirm` questions.
    pub(crate) confirms: ConfirmQueue<HostCall>,
    /// The command that opens a web page (`browser` in `config.toml`).
    pub(super) browser: Vec<String>,
    /// Open `ui/flow` overlays.
    pub(crate) flows: PluginFlows,
    /// Open `review/propose` sessions.
    pub(crate) reviews: PluginReviews,
    /// The map tab of each open flow (decision 0031).
    pub(crate) maps: MapTabs,
    /// Roots of the tabs plugins opened (`tab/open`).
    pub(crate) tabs: TabContextMap,
    /// The home screen a plugin draws when Ruvi starts without a file.
    pub(crate) home: HomeScreen,
    /// Docked tab inputs and transcript buffers (decision 0022).
    pub(crate) docked: Docked,
    /// The chat tabs plugins opened (decision 0032).
    pub(crate) chats: ChatTabs,
    /// The home tabs plugins opened (decision 0041).
    pub(crate) homes: HomeTabs,
    /// `review/resolved` notifications waiting to be sent.
    pub(super) resolved: Vec<ResolvedReview>,
    /// Where the cursor was when anchors were last looked up.
    anchor_probe: Option<(PathBuf, usize)>,
    /// A served call changed what is on screen.
    dirty: bool,
    /// A message about a review that arrived or a refused card, not yet shown.
    pub(super) announce: Option<String>,
    /// The last review that arrived, and what was said of it.
    pub(super) arrived: Option<(u64, String)>,
}

/// What the user reads when a review stays open instead of being applied.
pub(super) fn not_applied(err: &ResponseError) -> String {
    format!("Review not applied: {}", err.message)
}

impl PluginUi {
    /// The roots `editor/open`, `review/propose` and `chat/append` may reach for
    /// a plugin: the project root, its data directory and the roots of the tabs
    /// it opened.
    pub(super) fn allowed_roots(&self, plugin: &str, scope: &CallScope) -> Vec<Root> {
        let mut roots = vec![scope.project_root.clone(), scope.data_dir.clone()];
        roots.extend(tabs::tab_roots(&self.tabs, plugin).map(Root::at_real));
        roots
    }

    /// Answers `call` (one of the methods [`handles`] accepts). `ui/confirm`
    /// and `browser/open` are answered later, when the user picks a choice.
    pub(super) fn serve(&mut self, call: HostCall, editor: &mut EditorState, scope: &CallScope) {
        self.dirty = true;
        let Some(mut call) = self.ask_user(editor, call) else {
            return;
        };
        let params = std::mem::take(&mut call.params);
        let plugin = call.plugin.clone();
        let result = match call.method.as_str() {
            methods::UI_FLOW_OPEN => take_params::<UiFlowOpenParams>(params)
                .and_then(|p| self.flows.handle_open(&plugin, p))
                .map(|(result, jump)| {
                    self.jump(editor, &plugin, jump, scope);
                    to_value(&result)
                }),
            methods::UI_FLOW_UPDATE => take_params::<UiFlowUpdateParams>(params)
                .and_then(|p| self.flows.handle_update(&plugin, p))
                .map(|jump| self.jump(editor, &plugin, jump, scope)),
            methods::UI_FLOW_FOCUS => take_params::<UiFlowFocusParams>(params)
                .and_then(|p| Ok((p.flow.0, self.flows.handle_focus(&plugin, &p)?)))
                .map(|(flow, jump)| {
                    self.maps.show_cards(flow, &self.flows, editor);
                    self.jump(editor, &plugin, jump, scope)
                }),
            methods::UI_FLOW_CLOSE => take_params::<UiFlowCloseParams>(params)
                .and_then(|p| self.flows.handle_close(&plugin, p))
                .map(|()| Value::Null),
            methods::REVIEW_PROPOSE | methods::REVIEW_UPDATE | methods::REVIEW_FOCUS => {
                let roots = self.allowed_roots(&plugin, scope);
                self.serve_review(&plugin, &call.method, params, editor, &roots)
            }
            methods::TAB_OPEN => take_params::<TabOpenParams>(params)
                .and_then(|p| {
                    let granted: Vec<_> = call.granted.iter().copied().collect();
                    let tab_scope = tabs::TabOpenScope {
                        plugin: &plugin,
                        project_root: &scope.project_root,
                        plugin_data_dir: &scope.data_dir,
                        can_access_worktrees: tabs::can_access_worktrees(&granted),
                    };
                    self.open_tab(editor, tab_scope, &p)
                })
                .map(|result| to_value(&result)),
            methods::TAB_FOCUS => take_params::<TabFocusParams>(params)
                .and_then(|p| self.focus_tab(editor, &plugin, p))
                .map(|()| Value::Null),
            methods::HOME_UPDATE => take_params::<HomeUpdateParams>(params)
                .and_then(|p| self.homes.update(&plugin, p.tab, p.content))
                .map(|()| Value::Null),
            methods::HOME_CLOSE => take_params::<HomeCloseParams>(params)
                .and_then(|p| self.close_home(editor, &plugin, p))
                .map(|()| Value::Null),
            methods::UI_INPUT_OPEN => take_params::<UiInputOpenParams>(params)
                .and_then(|p| self.open_input(editor, &plugin, p))
                .map(|result| to_value(&result)),
            methods::UI_INPUT_RESTORE => take_params::<UiInputRestoreParams>(params)
                .and_then(|p| self.docked.restore(&plugin, &p))
                .map(|()| Value::Null),
            methods::UI_INPUT_STATUS => take_params::<UiInputStatusParams>(params)
                .and_then(|p| self.docked.set_status(&plugin, p))
                .map(|()| Value::Null),
            methods::CHAT_APPEND => take_params::<ChatAppendParams>(params)
                .and_then(|p| self.append_chat(editor, &plugin, p, scope))
                .map(|()| Value::Null),
            methods::CHAT_WRITE => take_params::<ChatWriteParams>(params)
                .and_then(|p| self.chats.write(editor, &plugin, &p))
                .map(|()| Value::Null),
            methods::CHAT_UPDATE => take_params::<ChatUpdateParams>(params)
                .and_then(|p| self.chats.update(editor, &plugin, &p))
                .map(|()| Value::Null),
            methods::CHAT_PENDING => take_params::<ChatPendingParams>(params)
                .and_then(|p| self.chats.set_pending(&plugin, &p))
                .map(|()| Value::Null),
            methods::CHAT_PLACE => take_params::<ChatPlaceParams>(params)
                .and_then(|p| self.chats.set_place(&plugin, p))
                .map(|()| Value::Null),
            methods::UI_PENDING => take_params::<UiPendingParams>(params)
                .and_then(|p| self.chats.set_items(&plugin, p))
                .map(|()| Value::Null),
            methods::UI_INPUT_CLOSE => take_params::<UiInputRefParams>(params)
                .and_then(|p| self.docked.close(editor, &plugin, p.input))
                .map(|()| Value::Null),
            methods::EDITOR_OPEN => take_params::<EditorOpenParams>(params)
                .and_then(|p| {
                    let roots = self.allowed_roots(&plugin, scope);
                    open::handle_editor_open(editor, &p, Some(scope.project_root.real()), &roots)
                })
                .map(|result| to_value(&result)),
            other => Err(ResponseError::new(
                error_codes::METHOD_NOT_FOUND,
                format!("`{other}` is not served here"),
            )),
        };
        call.respond(result);
    }

    /// Moves the editor to where a flow node of `plugin` points. Buffer
    /// targets need the permissions and pass the path checks of
    /// `editor/open` (decision 0013); review targets focus that review.
    /// Returns `null` for the call that caused it.
    pub(super) fn jump(
        &mut self,
        editor: &mut EditorState,
        plugin: &str,
        jump: Option<FlowJumpTarget>,
        scope: &CallScope,
    ) -> Value {
        match jump {
            Some(FlowJumpTarget::Buffer { .. }) if !scope.reads_project => {
                self.announce = Some(open::card_refused(plugin));
            }
            Some(FlowJumpTarget::Buffer { path, line, .. }) => {
                let params = EditorOpenParams {
                    path: path.to_string_lossy().into_owned(),
                    line,
                    col: None,
                    target: OpenTarget::Current,
                    focus: true,
                };
                let roots = self.allowed_roots(plugin, scope);
                if let Err(err) = open::handle_editor_open(
                    editor,
                    &params,
                    Some(scope.project_root.real()),
                    &roots,
                ) {
                    tracing::debug!(target: "ruvi::plugin", "flow jump refused: {}", err.message);
                }
                self.anchor_probe = line.map(|l| (path, l));
            }
            Some(FlowJumpTarget::Review {
                review,
                file,
                hunk,
                lines,
                layout,
            }) => {
                let hunk =
                    hunk.or_else(|| self.reviews.hunk_on(review.0, file.as_deref()?, lines?));
                let mut sessions = self.reviews.store().sessions().iter();
                let owner = sessions.find(|s| s.id == review.0);
                let owner = owner.map(|s| s.plugin.clone());
                if let Some(plugin) = owner {
                    let params = ReviewFocusParams {
                        review,
                        file: file.map(|f| f.to_string_lossy().into_owned()),
                        hunk,
                        layout,
                        note: None,
                    };
                    if self.is_viewing(review.0, editor) {
                        let _ = self.reviews.focus(&plugin, &params, editor);
                    } else {
                        let reviews = &mut self.reviews;
                        let _ = editor.in_background(|e| reviews.focus(&plugin, &params, e));
                    }
                }
            }
            // Plugin views keep their own scroll position for now.
            Some(FlowJumpTarget::View { .. }) | None => {}
        }
        Value::Null
    }

    /// "Code as button": when the cursor rests on a line a flow node is
    /// anchored to, that node becomes the active one. Returns `true` when the
    /// overlay changed.
    pub(super) fn follow_cursor(&mut self, editor: &EditorState) -> bool {
        let in_review = self.reviews.in_tab(editor.active_tab_id()).is_some();
        if !self.flows.has_open() || in_review {
            self.anchor_probe = None;
            return false;
        }
        let Some(path) = editor.active_buffer().path().cloned() else {
            return false;
        };
        let here = (path, editor.cursor_row_byte_col().0.0);
        if self.anchor_probe.as_ref() == Some(&here) {
            return false;
        }
        let active =
            |flows: &PluginFlows| flows.active_snapshot().map(|s| (s.id, s.active_node.id));
        let before = active(&self.flows);
        let _ = self.flows.activate_at_buffer_line(&here.0, here.1);
        self.anchor_probe = Some(here);
        active(&self.flows) != before
    }

    /// Finishes review `id`: applies the accepted hunks and queues
    /// `review/resolved`. Returns the message to show when it cannot apply.
    pub(crate) fn finish_review(&mut self, id: u64, editor: &mut EditorState) -> Option<String> {
        let back = self.back_from_map(id, editor);
        match self.reviews.finish(id, editor) {
            Ok(resolved) => {
                self.resolved.push(resolved);
                leave_ended_map(back, editor);
                None
            }
            Err(err) => Some(not_applied(&err)),
        }
    }

    /// Cancels review `id`: nothing is applied.
    pub(crate) fn cancel_review(&mut self, id: u64, editor: &mut EditorState) {
        let back = self.back_from_map(id, editor);
        self.resolved.extend(self.reviews.cancel(id, editor));
        leave_ended_map(back, editor);
    }

    /// Copies the user's edits and cursor into the open reviews, makes the
    /// flow node of the hunk under the cursor active, and cancels a review
    /// whose tab the user broke (nothing is applied). Returns whether the
    /// screen changed.
    pub(super) fn sync_reviews(&mut self, editor: &mut EditorState) -> bool {
        let (changed, broken) = self.reviews.sync(editor);
        for id in &broken {
            self.resolved.extend(self.reviews.cancel(*id, editor));
        }
        if changed && let Some((session, _)) = self.reviews.here(editor) {
            let review = ReviewId(session.id);
            let hunk = session.active_hunk;
            if let Some(file) = session.files.get(session.active_file) {
                let path = file.path.clone();
                let _ = self
                    .flows
                    .activate_at_review_hunk(review, &path, Some(hunk));
            }
        }
        changed || !broken.is_empty()
    }

    /// Every plugin that owns a dialog, flow, review, tab or the home.
    pub(super) fn owners(&self) -> BTreeSet<String> {
        self.confirms
            .owners()
            .into_iter()
            .chain(self.flows.owners())
            .chain(
                self.reviews
                    .store()
                    .sessions()
                    .iter()
                    .map(|s| s.plugin.as_str()),
            )
            .chain(
                self.tabs
                    .iter()
                    .filter_map(|(_, c)| c.owner_plugin.as_deref()),
            )
            .chain(self.reviews.accepted_owners())
            .chain(self.home.owner())
            .chain(self.docked.owners())
            .map(str::to_owned)
            .collect()
    }

    /// Forgets everything owned by plugins that are no longer running and
    /// the tabs that were closed. `ui/confirm` calls still waiting are
    /// answered with `REQUEST_CANCELLED`. Returns whether anything went.
    pub(super) fn retain_running(
        &mut self,
        editor: &mut EditorState,
        running: &BTreeSet<String>,
    ) -> bool {
        let gone: Vec<String> = self
            .owners()
            .into_iter()
            .filter(|owner| !running.contains(owner))
            .collect();
        let unmarked = editor.retain_plugin_diagnostics(running);
        for plugin in &gone {
            self.confirms.drop_plugin(plugin).cancel_all();
            self.flows.drop_plugin(plugin);
            self.reviews.drop_plugin(plugin, editor);
            tabs::drop_plugin_tabs(&mut self.tabs, plugin);
            self.home.drop_plugin(plugin);
        }
        let names: Vec<String> = running.iter().cloned().collect();
        self.homes.retain(editor, &names);
        let tabs_before = self.tabs.len();
        tabs::follow_opened_files(&mut self.tabs, editor);
        tabs::prune_closed_tabs(&mut self.tabs, editor);
        let docked = self.docked.retain(editor, running);
        self.chats.retain(editor, &names);
        !gone.is_empty() || self.tabs.len() != tabs_before || docked || unmarked
    }

    /// Opens and closes the map tabs with their flows (decision 0031).
    /// Returns whether the screen changed.
    pub(super) fn sync_maps(&mut self, editor: &mut EditorState) -> bool {
        let synced = self.maps.sync(&mut self.flows, &self.reviews, editor);
        self.maps.follow_plugins(&mut self.flows, editor) || synced
    }

    /// Whether the active tab is a flow's map tab.
    #[must_use]
    pub fn in_map_tab(&self, editor: &EditorState) -> bool {
        self.maps.flow_in(editor.active_tab_id()).is_some()
    }

    /// Whether the active flow's step card shows in the active tab, and
    /// takes its keys there: a flow that walks through a review only in
    /// that review's tab, any other flow in every tab but a map tab.
    #[must_use]
    pub fn step_card_here(&self, editor: &EditorState) -> bool {
        let here = editor.active_tab_id();
        if self.maps.flow_in(here).is_some() {
            return false;
        }
        let Some(session) = self.flows.active() else {
            return false;
        };
        match super::arrivals::review_of(session) {
            Some(review) => self.reviews.tab_of(review) == Some(here),
            None => true,
        }
    }

    /// Whether a served call changed what is on screen since the last call.
    pub(super) fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }

    /// The notifications queued since the last call.
    pub(super) fn take_notices(&mut self) -> Vec<Notice> {
        let flows = self.flows.take_outgoing().into_iter().map(|out| match out {
            FlowOutgoing::Action { plugin, params } => Notice {
                plugin,
                method: methods::UI_FLOW_ACTION,
                params: to_value(&params),
            },
            FlowOutgoing::Closed { plugin, params } => Notice {
                plugin,
                method: methods::UI_FLOW_CLOSED,
                params: to_value(&params),
            },
        });
        let reviews = self.resolved.drain(..).map(|r| Notice {
            plugin: r.plugin,
            method: methods::REVIEW_RESOLVED,
            params: to_value(&r.params),
        });
        let home = self.home.take_outgoing().into_iter().map(|closed| Notice {
            plugin: closed.plugin,
            method: methods::UI_CLOSED,
            params: to_value(&ViewRef { view: HOME_VIEW }),
        });
        let docked = self.docked.take_outgoing();
        let chats = self.chats.take_outgoing();
        let homes = self.homes.take_outgoing();
        let inputs = docked.into_iter().chain(chats).chain(homes);
        flows.chain(reviews).chain(home).chain(inputs).collect()
    }
}

#[cfg(test)]
#[path = "host_ui_tests.rs"]
mod tests;

#[cfg(all(test, unix))]
#[path = "roots_tests.rs"]
mod roots_tests;
