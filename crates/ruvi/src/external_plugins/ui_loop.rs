//! The event-loop side of the plugin dialogs, flows, reviews and tabs
//! ([`PluginUi`]): keys and clicks, and what happens after the plugins'
//! calls were served (notifications, cleanup when a plugin stops).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use ruvi_core::editor::EditorState;
use ruvi_core::flow::FlowViewMode;
use ruvi_modal::KeyPress;
use ruvi_protocols::plugin_host::{HostCall, PluginState};

use super::Externals;
use super::host_ui::{CallScope, PluginUi};
use super::review_keys::ReviewKeyOutcome;

/// The roots a plugin may reach (see [`CallScope`]). A plugin Ruvi does not
/// know gets the project root as its data directory too.
fn scope_for<'a>(
    project_root: &'a Path,
    data_dirs: &'a BTreeMap<String, PathBuf>,
    plugin: &str,
) -> CallScope<'a> {
    CallScope {
        project_root,
        data_dir: data_dirs.get(plugin).map_or(project_root, PathBuf::as_path),
    }
}

/// What [`Externals::flush_plugin_ui`] did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UiFlush {
    /// Whether the screen needs a redraw.
    pub redraw: bool,
}

impl Externals {
    /// Serves one of the calls [`super::host_ui::handles`] accepts.
    pub(super) fn serve_plugin_ui(&mut self, call: HostCall, editor: &mut EditorState) {
        let scope = scope_for(&self.project_root, &self.data_dirs, &call.plugin);
        self.ui.serve(call, editor, scope);
    }

    /// The plugin dialogs, flows, reviews and tabs.
    #[must_use]
    pub const fn plugin_ui(&self) -> &PluginUi {
        &self.ui
    }

    /// The plugin dialogs, flows, reviews and tabs, to answer a dialog.
    pub const fn plugin_ui_mut(&mut self) -> &mut PluginUi {
        &mut self.ui
    }

    /// Names of the plugins that own something on screen or in the queue
    /// but are no longer running.
    #[must_use]
    pub fn stopped_ui_owners(&self) -> Vec<String> {
        let running = self.running();
        self.ui
            .owners()
            .into_iter()
            .filter(|owner| !running.contains(owner))
            .collect()
    }

    pub(super) fn running(&self) -> BTreeSet<String> {
        self.host
            .status()
            .into_iter()
            .filter(|(_, status)| status.state == PluginState::Running)
            .map(|(name, _)| name)
            .collect()
    }

    /// Feeds a key to the review or flow on screen. The review takes every
    /// key; the flow takes its own keys (`:help plugin-flow`), only when
    /// `normal` (Normal mode with no keys pending), and lets the others
    /// through.
    pub(crate) fn plugin_ui_key(
        &mut self,
        key: KeyPress,
        editor: &mut EditorState,
        normal: bool,
    ) -> ReviewKeyOutcome {
        let outcome = self.ui.handle_review_key(key, editor);
        if outcome != ReviewKeyOutcome::NotHandled || !normal || !self.ui.flows.has_open() {
            return outcome;
        }
        let owner = self.ui.flows.active_snapshot().map(|s| s.plugin);
        let flow = self.ui.flows.handle_key(key);
        if !flow.consumed {
            return ReviewKeyOutcome::NotHandled;
        }
        if let (Some(jump), Some(owner)) = (flow.jump, owner) {
            let scope = scope_for(&self.project_root, &self.data_dirs, &owner);
            self.ui.jump(editor, Some(jump), scope);
        }
        ReviewKeyOutcome::Handled
    }

    /// A left click at `(col, row)` on a `cols` x `rows` screen. In map mode
    /// the flow takes it and selects the box under it. Returns whether the
    /// click was taken.
    pub fn plugin_ui_click(
        &mut self,
        editor: &mut EditorState,
        (cols, rows): (u16, u16),
        (col, row): (u16, u16),
    ) -> bool {
        let Some(snapshot) = self.ui.flows.active_snapshot() else {
            return false;
        };
        if snapshot.mode != FlowViewMode::Map {
            return false;
        }
        let jump = self.ui.flows.handle_map_click(cols, rows, col, row);
        let scope = scope_for(&self.project_root, &self.data_dirs, &snapshot.plugin);
        self.ui.jump(editor, jump, scope);
        true
    }

    /// Removes the home screen for good once the user started working:
    /// `working` is true when a file is open, the text changed or Insert
    /// mode started. Returns whether the home was on screen.
    pub fn dismiss_home(&mut self, working: bool) -> bool {
        working && self.ui.home.is_pending() && self.ui.home.dismiss()
    }

    /// Sends the queued notifications (`ui/flow/action`, `ui/flow/closed`,
    /// `review/resolved`), forgets what stopped plugins and closed tabs
    /// owned, and follows the cursor onto flow anchors. Call once per tick,
    /// after the dialog of a stopped plugin was closed (see
    /// [`Self::stopped_ui_owners`]).
    pub fn flush_plugin_ui(&mut self, editor: &mut EditorState) -> UiFlush {
        let running = self.running();
        let mut redraw = self.ui.retain_running(editor, &running);
        for notice in self.ui.take_notices() {
            self.host
                .notify(&notice.plugin, notice.method, notice.params);
        }
        redraw |= self.ui.docked.sync_rows(editor);
        redraw |= self.ui.follow_cursor(editor);
        redraw |= self.ui.take_dirty();
        UiFlush { redraw }
    }
}
