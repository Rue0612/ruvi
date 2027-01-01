//! The event-loop side of the plugin dialogs, flows, reviews and tabs
//! ([`PluginUi`]): keys and clicks, and what happens after the plugins'
//! calls were served (notifications, cleanup when a plugin stops).

use std::collections::{BTreeMap, BTreeSet};

use ruvi_core::editor::EditorState;
use ruvi_core::flow::HOST_OWNER;
use ruvi_core::sandbox::ProjectRoot;
use ruvi_modal::KeyPress;
use ruvi_protocols::plugin::methods;
use ruvi_protocols::plugin_host::{HostCall, PluginState};

use super::Externals;
use super::host_ui::{CallScope, PluginUi};
use super::roots::Root;

/// The roots a plugin may reach (see [`CallScope`]). Without a project that
/// is only its data directory; an empty path is no root at all.
fn scope_for(
    project: Option<&ProjectRoot>,
    data_dirs: &BTreeMap<String, Root>,
    project_readers: &BTreeSet<String>,
    plugin: &str,
) -> CallScope {
    let project = project.map(Root::from);
    let data_dir = data_dirs.get(plugin).cloned();
    CallScope {
        project_root: project.clone().or(data_dir.clone()).unwrap_or_default(),
        data_dir: data_dir.or(project).unwrap_or_default(),
        reads_project: project_readers.contains(plugin),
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
        let scope = scope_for(
            self.project.as_ref(),
            &self.data_dirs,
            &self.project_readers,
            &call.plugin,
        );
        self.ui.serve(call, editor, &scope);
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

    /// Who may own something on the screen: the plugins that run, and Ruvi.
    pub(super) fn running(&self) -> BTreeSet<String> {
        self.host
            .status()
            .into_iter()
            .filter(|(_, status)| status.state == PluginState::Running)
            .map(|(name, _)| name)
            .chain([HOST_OWNER.to_owned()])
            .collect()
    }

    /// Feeds a key to the flow on screen. The flow takes its own keys
    /// (`:help plugin-flow`), only when `normal` (Normal mode with no keys
    /// pending), and lets the others through. Returns whether it took the
    /// key. A review takes no key: its actions are keys of `[keymaps]`.
    pub(crate) fn plugin_ui_key(
        &mut self,
        key: KeyPress,
        editor: &mut EditorState,
        normal: bool,
    ) -> bool {
        if !normal || !self.ui.flows.has_open() || !self.ui.step_card_here(editor) {
            return false;
        }
        let owner = self.ui.flows.active_snapshot().map(|s| s.plugin);
        let flow = self.ui.flows.handle_key(key);
        if !flow.consumed {
            return false;
        }
        if let (Some(jump), Some(owner)) = (flow.jump, owner) {
            let scope = scope_for(
                self.project.as_ref(),
                &self.data_dirs,
                &self.project_readers,
                &owner,
            );
            self.ui.jump(editor, &owner, Some(jump), &scope);
        }
        true
    }

    /// A left click at `(col, row)`. In a map tab the map takes it and
    /// selects the box or filter under it. Returns whether the click was
    /// taken.
    pub fn plugin_ui_click(&mut self, editor: &mut EditorState, (col, row): (u16, u16)) -> bool {
        let ui = &mut self.ui;
        ui.typing_here(editor)
            || ui.menu_click(editor, (col, row))
            || ui.maps.click(&mut ui.flows, editor, (col, row))
    }

    /// The mouse moved to `(col, row)` with the left button held. Returns
    /// whether the map moved with it.
    pub fn plugin_ui_drag(&mut self, editor: &EditorState, at: (u16, u16)) -> bool {
        self.ui.maps.drag(&mut self.ui.flows, editor, at)
    }

    /// The left button was let go. Returns whether it held the map.
    pub fn plugin_ui_release(&mut self) -> bool {
        self.ui.maps.release()
    }

    /// Moves the map's glide on to `now`. Returns whether to redraw.
    pub fn glide_maps(&mut self, editor: &EditorState, now: std::time::Instant) -> bool {
        self.ui.maps.animate(&self.ui.flows, editor, now)
    }

    /// The time until the next frame of the map's glide, while one runs.
    #[must_use]
    pub fn glide_wait(&self) -> Option<std::time::Duration> {
        self.ui.maps.motion_wait()
    }

    /// Removes the home screen for good once the user started working:
    /// `working` is true when a file is open, the text changed or Insert
    /// mode started. Returns whether the home was on screen.
    pub fn dismiss_home(&mut self, working: bool) -> bool {
        working && self.ui.home.is_pending() && self.ui.home.dismiss()
    }

    /// Sends the queued notifications (`ui/flow/action`, `ui/flow/closed`,
    /// `review/resolved`, `review/undone`), forgets what stopped plugins and closed tabs
    /// owned, and follows the cursor onto flow anchors. Call once per tick,
    /// after the dialog of a stopped plugin was closed (see
    /// [`Self::stopped_ui_owners`]).
    pub fn flush_plugin_ui(&mut self, editor: &mut EditorState) -> UiFlush {
        let running = self.running();
        let mut redraw = self.ui.retain_running(editor, &running);
        redraw |= self.ui.sync_reviews(editor);
        redraw |= self.ui.sync_maps(editor);
        self.ui.pulls.forget_closed(editor);
        redraw |= self.ui.pulls.take_changed();
        self.ask_openers();
        self.send_comments();
        for notice in self.ui.take_notices() {
            self.host
                .notify(&notice.plugin, notice.method, notice.params);
        }
        // After the `review/resolved` that says what was accepted.
        for (plugin, params) in self.ui.reviews.take_undone(editor) {
            let params = super::to_value(&params);
            self.host.notify(&plugin, methods::REVIEW_UNDONE, params);
        }
        redraw |= self.ui.docked.sync_rows(editor);
        redraw |= self.ui.follow_cursor(editor);
        redraw |= self.ui.take_dirty();
        UiFlush { redraw }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Without a project a plugin reaches its data directory only, not the
    /// directory Ruvi was started in.
    #[test]
    fn a_plugin_without_a_project_reaches_only_its_data() {
        let data_dirs = BTreeMap::from([("demo".to_owned(), Root::at_real("/data/demo".into()))]);
        let scope = scope_for(None, &data_dirs, &BTreeSet::new(), "demo");
        assert_eq!(scope.project_root, scope.data_dir);
        assert_eq!(scope.data_dir, data_dirs["demo"]);
        assert!(!scope.reads_project);
        let work = ProjectRoot::new("/work".as_ref());
        let readers = BTreeSet::from(["demo".to_owned()]);
        let scope = scope_for(Some(&work), &data_dirs, &readers, "demo");
        assert_eq!(scope.project_root, Root::from(&work));
        assert!(scope.reads_project);
    }
}
