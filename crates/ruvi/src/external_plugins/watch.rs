//! Per-frame traffic to the plugins: state events (`TextChanged`,
//! `CursorMoved`, `ModeChanged`) and what the views queued.

use ruvi_core::editor::EditorState;
use ruvi_core::plugin_api::STATE_EVENT_NAMES;
use ruvi_modal::ModalEngine;
use ruvi_protocols::plugin::{ViewRef, methods};
use ruvi_protocols::plugin_host::PluginState;

use super::views::{Outgoing, PluginViews};
use super::{Externals, editor};

impl Externals {
    /// Sends `TextChanged`, `CursorMoved` and `ModeChanged` for what changed
    /// since the last call. Call once per screen update: each event goes out
    /// at most once per call, however many keys were typed in between.
    pub fn watch(&mut self, editor: &mut EditorState, modal: &ModalEngine) {
        if !self.streams.is_empty() {
            let status = self.host.status();
            self.streams.retain(editor, |plugin| {
                status
                    .get(plugin)
                    .is_some_and(|s| s.state == PluginState::Running)
            });
        }
        let wanted: Vec<&str> = STATE_EVENT_NAMES
            .iter()
            .copied()
            .filter(|name| self.host.wants_event(name))
            .collect();
        if wanted.is_empty() {
            // Forget the state, so a later subscriber does not get a change
            // that happened before it asked.
            self.watched = None;
            return;
        }
        let now = editor::Watched::take(editor, modal);
        let events = self
            .watched
            .as_ref()
            .map(|before| editor::state_events(before, &now))
            .unwrap_or_default();
        self.watched = Some(now);
        for params in events {
            if wanted.contains(&params.event.as_str()) {
                let name = params.event.clone();
                let value = serde_json::to_value(&params).unwrap_or_default();
                self.host.emit(&name, value);
            }
        }
    }

    /// Sends what the views queued (`ui/key`, `ui/field/submit`, `ui/closed`) to the plugins, and
    /// closes the views of plugins that are no longer running. Returns `true`
    /// when a view was closed, so the screen needs a redraw.
    pub fn flush_views(&mut self, views: &mut PluginViews) -> bool {
        let status = self.host.status();
        let gone: Vec<String> = views
            .owners()
            .into_iter()
            .filter(|owner| {
                status
                    .get(*owner)
                    .is_none_or(|s| s.state != PluginState::Running)
            })
            .map(str::to_owned)
            .collect();
        let closed = !gone.is_empty();
        for owner in gone {
            views.close_all_of(&owner);
        }
        views.set_screen(self.screen);
        for outgoing in views.take_outgoing() {
            match outgoing {
                Outgoing::Key { plugin, params } => {
                    self.host
                        .notify(&plugin, methods::UI_KEY, super::to_value(&params));
                }
                Outgoing::Field { plugin, params } => {
                    self.host
                        .notify(&plugin, methods::UI_FIELD_SUBMIT, super::to_value(&params));
                }
                Outgoing::Resized { plugin, params } => {
                    self.host
                        .notify(&plugin, methods::UI_RESIZED, super::to_value(&params));
                }
                Outgoing::Closed { plugin, view } => {
                    self.host.notify(
                        &plugin,
                        methods::UI_CLOSED,
                        super::to_value(&ViewRef { view }),
                    );
                }
            }
        }
        closed
    }
}
