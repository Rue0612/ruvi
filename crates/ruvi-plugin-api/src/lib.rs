//! `Plugin` trait and lifecycle event bus (ARCHITECTURE.md contract 5).
//!
//! This crate is the stable surface plugins build against, so a plugin can
//! live in its own repository and depend only on `ruvi-plugin-api`. The
//! editor, key and drawing types a plugin touches are re-exported below.
//!
//! Built-in UI features (file tree, statusline, which-key, ...) implement
//! [`Plugin`] and live in a [`PluginHost`]. The host:
//!
//! - loads each plugin from a declarative [`PluginSpec`] either at startup or
//!   lazily, on the first command or event it cares about;
//! - delivers lifecycle [`PluginEvent`]s (`BufReadPost`, `InsertEnter`, ...)
//!   only to plugins subscribed to that [`EventKind`];
//! - routes `<prefix>.*` commands, keys and mouse input of a focused popup,
//!   and drawing on top of the editor.
//!
//! Plugins never mutate the editor directly: they read it through
//! [`PluginContext`] and ask the host for changes with [`HostRequest`]s, which
//! the event loop applies in order.

#![forbid(unsafe_code)]

use std::any::Any;
use std::path::PathBuf;

/// Editor, modal and UI crates plugins read from and draw with.
pub use ruvi_core as core;
pub use ruvi_modal as modal;
pub use ruvi_tui as tui;

use ruvi_core::editor::{BufferId, EditorState, YankEvent};
use ruvi_modal::{CommandId, KeyHints, KeyPress, KeymapRegistry};
use ruvi_tui::ui::{CellGrid, MouseEvent, UiTheme};

/// Kinds of [`PluginEvent`] a plugin can subscribe to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EventKind {
    /// A file was read into a new buffer.
    BufReadPost,
    /// A buffer was written to its file.
    BufWritePost,
    /// Insert mode started.
    InsertEnter,
    /// Insert mode ended.
    InsertLeave,
    /// Text was yanked or deleted into a register.
    TextYankPost,
    /// No key was pressed for `updatetime` in Normal mode.
    CursorHold,
    /// The theme was (re)loaded.
    ColorScheme,
    /// A file or directory was renamed or moved on disk.
    FileDidRename,
    /// The keys that can follow the ones typed so far changed.
    KeyHints,
}

/// A lifecycle event delivered to subscribed plugins.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PluginEvent {
    /// A file was read into a new buffer.
    BufReadPost {
        /// The new buffer.
        buffer: BufferId,
        /// The file it was read from.
        path: PathBuf,
    },
    /// A buffer was written to its file.
    BufWritePost {
        /// The written buffer.
        buffer: BufferId,
        /// The file it was written to.
        path: PathBuf,
    },
    /// Insert mode started.
    InsertEnter,
    /// Insert mode ended.
    InsertLeave,
    /// Text was yanked or deleted into a register.
    TextYankPost(YankEvent),
    /// No key was pressed for `updatetime` in Normal mode.
    CursorHold,
    /// The theme was (re)loaded.
    ColorScheme,
    /// A file or directory was renamed or moved on disk.
    FileDidRename {
        /// Path before the rename.
        old_path: PathBuf,
        /// Path after the rename.
        new_path: PathBuf,
    },
    /// Hints for what can follow the keys typed so far; `None` when no
    /// multi-key command is in progress.
    KeyHints(Option<KeyHints>),
}

impl PluginEvent {
    /// The [`EventKind`] plugins subscribe to for this event.
    #[must_use]
    pub const fn kind(&self) -> EventKind {
        match self {
            Self::BufReadPost { .. } => EventKind::BufReadPost,
            Self::BufWritePost { .. } => EventKind::BufWritePost,
            Self::InsertEnter => EventKind::InsertEnter,
            Self::InsertLeave => EventKind::InsertLeave,
            Self::TextYankPost(_) => EventKind::TextYankPost,
            Self::CursorHold => EventKind::CursorHold,
            Self::ColorScheme => EventKind::ColorScheme,
            Self::FileDidRename { .. } => EventKind::FileDidRename,
            Self::KeyHints(_) => EventKind::KeyHints,
        }
    }
}

/// A change a plugin asks the host to make on its behalf.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostRequest {
    /// Open this file in the active window.
    OpenFile(PathBuf),
    /// Put this text in the unnamed register (and clipboard).
    Yank(String),
    /// Show this message on the command line.
    Message(String),
    /// A path was renamed on disk: retarget open buffers and file watches.
    PathRenamed {
        /// Path before the rename.
        old_path: PathBuf,
        /// Path after the rename.
        new_path: PathBuf,
    },
    /// A path was removed from disk (moved to trash).
    PathRemoved(PathBuf),
}

/// What a plugin sees while it handles an event, command or input.
pub struct PluginContext<'a> {
    /// The editor, read-only.
    pub editor: &'a EditorState,
    /// The key bindings, for plugins that resolve their own keys.
    pub registry: &'a KeymapRegistry,
    /// Terminal size `(cols, rows)`.
    pub term_size: (u16, u16),
    requests: &'a mut Vec<HostRequest>,
}

impl PluginContext<'_> {
    /// Asks the host to apply `request` once the plugin returns.
    pub fn request(&mut self, request: HostRequest) {
        self.requests.push(request);
    }
}

/// A built-in feature driven by the host. Every method has a do-nothing
/// default, so a plugin implements only what it uses.
pub trait Plugin: Any {
    /// Unique name, matching its [`PluginSpec`].
    fn name(&self) -> &'static str;

    /// Delivers a subscribed lifecycle event (see [`PluginSpec::events`]).
    fn on_event(&mut self, _event: &PluginEvent, _cx: &mut PluginContext<'_>) {}

    /// Runs a command whose id starts with the plugin's
    /// [`PluginSpec::command_prefix`]. Returns `false` for unknown commands.
    fn handle_command(&mut self, _cmd: &CommandId, _cx: &mut PluginContext<'_>) -> bool {
        false
    }

    /// `true` while the plugin captures keyboard and mouse input (an open popup).
    fn has_focus(&self) -> bool {
        false
    }

    /// Handles a key while the plugin has focus.
    fn handle_key(&mut self, _key: KeyPress, _cx: &mut PluginContext<'_>) {}

    /// Handles mouse input while the plugin has focus. Returns `true` when
    /// something changed and the screen needs a redraw.
    fn handle_mouse(&mut self, _mouse: MouseEvent, _cx: &mut PluginContext<'_>) -> bool {
        false
    }

    /// Draws the plugin on top of the editor, after the editor is drawn.
    fn render(&self, _grid: &mut CellGrid, _theme: &UiTheme) {}
}

/// When a plugin is created.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadOn {
    /// While the host starts, after Frame 1.
    Startup,
    /// On the first command with its prefix, or first subscribed event.
    Lazy,
}

/// Declarative description of a plugin, registered before it exists.
pub struct PluginSpec {
    /// Unique plugin name.
    pub name: &'static str,
    /// When to create it.
    pub load_on: LoadOn,
    /// Events it receives.
    pub events: &'static [EventKind],
    /// Commands it handles: ids starting with `"<prefix>."`.
    pub command_prefix: Option<&'static str>,
    /// Creates the plugin.
    pub factory: Box<dyn FnOnce() -> Box<dyn Plugin>>,
}

struct Slot {
    name: &'static str,
    events: &'static [EventKind],
    command_prefix: Option<&'static str>,
    state: SlotState,
}

enum SlotState {
    Pending(Box<dyn FnOnce() -> Box<dyn Plugin>>),
    Loaded(Box<dyn Plugin>),
    /// Briefly empty while the factory runs.
    Empty,
}

/// Owns the plugins and routes events, commands and input to them.
#[derive(Default)]
pub struct PluginHost {
    slots: Vec<Slot>,
}

impl std::fmt::Debug for PluginHost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list()
            .entries(self.slots.iter().map(|s| (s.name, s.is_loaded())))
            .finish()
    }
}

impl Slot {
    const fn is_loaded(&self) -> bool {
        matches!(self.state, SlotState::Loaded(_))
    }

    fn plugin(&self) -> Option<&dyn Plugin> {
        match &self.state {
            SlotState::Loaded(p) => Some(p.as_ref()),
            _ => None,
        }
    }

    fn load(&mut self) -> &mut dyn Plugin {
        if let SlotState::Pending(_) = self.state {
            let SlotState::Pending(factory) = std::mem::replace(&mut self.state, SlotState::Empty)
            else {
                unreachable!()
            };
            self.state = SlotState::Loaded(factory());
            tracing::debug!(plugin = self.name, "plugin loaded");
        }
        match &mut self.state {
            SlotState::Loaded(p) => p.as_mut(),
            _ => unreachable!("plugin factory did not return"),
        }
    }

    fn handles_command(&self, cmd: &CommandId) -> bool {
        self.command_prefix.is_some_and(|prefix| {
            cmd.as_str()
                .strip_prefix(prefix)
                .is_some_and(|rest| rest.starts_with('.'))
        })
    }
}

impl PluginHost {
    /// Creates an empty host.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers `spec`, creating the plugin now when it loads on startup.
    ///
    /// # Panics
    /// When a plugin with the same name is already registered.
    pub fn register(&mut self, spec: PluginSpec) {
        assert!(
            self.slots.iter().all(|s| s.name != spec.name),
            "plugin {} registered twice",
            spec.name
        );
        let mut slot = Slot {
            name: spec.name,
            events: spec.events,
            command_prefix: spec.command_prefix,
            state: SlotState::Pending(spec.factory),
        };
        if spec.load_on == LoadOn::Startup {
            slot.load();
        }
        self.slots.push(slot);
    }

    /// `true` once the plugin named `name` exists.
    #[must_use]
    pub fn is_loaded(&self, name: &str) -> bool {
        self.slots.iter().any(|s| s.name == name && s.is_loaded())
    }

    /// `true` when any registered plugin (loaded or not) wants `kind`.
    #[must_use]
    pub fn wants(&self, kind: EventKind) -> bool {
        self.slots.iter().any(|s| s.events.contains(&kind))
    }

    /// Creates the plugin named `name` now if it is still pending. Returns
    /// `false` when no such plugin is registered.
    pub fn load(&mut self, name: &str) -> bool {
        self.slots
            .iter_mut()
            .find(|s| s.name == name)
            .map(Slot::load)
            .is_some()
    }

    /// The plugin of type `T`, if it is loaded.
    pub fn get_mut<T: Plugin>(&mut self) -> Option<&mut T> {
        self.slots
            .iter_mut()
            .find_map(|slot| match &mut slot.state {
                SlotState::Loaded(p) => {
                    let loaded: &mut dyn Any = p.as_mut();
                    loaded.downcast_mut::<T>()
                }
                _ => None,
            })
    }

    /// The plugin of type `T`, if it is loaded.
    #[must_use]
    pub fn get<T: Plugin>(&self) -> Option<&T> {
        self.slots.iter().find_map(|slot| {
            let loaded: &dyn Any = slot.plugin()?;
            loaded.downcast_ref::<T>()
        })
    }

    /// Delivers `event` to every plugin subscribed to its kind (loading lazy
    /// ones), in registration order.
    pub fn emit(
        &mut self,
        event: &PluginEvent,
        editor: &EditorState,
        registry: &KeymapRegistry,
        term_size: (u16, u16),
    ) -> Vec<HostRequest> {
        let kind = event.kind();
        let mut requests = Vec::new();
        for slot in &mut self.slots {
            if slot.events.contains(&kind) {
                let mut cx = PluginContext {
                    editor,
                    registry,
                    term_size,
                    requests: &mut requests,
                };
                slot.load().on_event(event, &mut cx);
            }
        }
        requests
    }

    /// Runs `cmd` in the plugin owning its prefix (loading it if needed).
    /// Returns `None` when no plugin owns the command.
    pub fn dispatch_command(
        &mut self,
        cmd: &CommandId,
        editor: &EditorState,
        registry: &KeymapRegistry,
        term_size: (u16, u16),
    ) -> Option<Vec<HostRequest>> {
        let slot = self.slots.iter_mut().find(|s| s.handles_command(cmd))?;
        let mut requests = Vec::new();
        let mut cx = PluginContext {
            editor,
            registry,
            term_size,
            requests: &mut requests,
        };
        if !slot.load().handle_command(cmd, &mut cx) {
            tracing::debug!(
                plugin = slot.name,
                cmd = cmd.as_str(),
                "unknown plugin command"
            );
        }
        Some(requests)
    }

    /// `true` while a loaded plugin captures input.
    #[must_use]
    pub fn has_focus(&self) -> bool {
        self.focused_index().is_some()
    }

    fn focused_index(&self) -> Option<usize> {
        self.slots
            .iter()
            .rposition(|s| s.plugin().is_some_and(Plugin::has_focus))
    }

    /// Sends `key` to the focused plugin. Returns `None` when none has focus.
    pub fn handle_key(
        &mut self,
        key: KeyPress,
        editor: &EditorState,
        registry: &KeymapRegistry,
        term_size: (u16, u16),
    ) -> Option<Vec<HostRequest>> {
        let idx = self.focused_index()?;
        let mut requests = Vec::new();
        let mut cx = PluginContext {
            editor,
            registry,
            term_size,
            requests: &mut requests,
        };
        self.slots[idx].load().handle_key(key, &mut cx);
        Some(requests)
    }

    /// Sends `mouse` to the focused plugin. Returns `None` when none has
    /// focus, else whether a redraw is needed and the plugin's requests.
    pub fn handle_mouse(
        &mut self,
        mouse: MouseEvent,
        editor: &EditorState,
        registry: &KeymapRegistry,
        term_size: (u16, u16),
    ) -> Option<(bool, Vec<HostRequest>)> {
        let idx = self.focused_index()?;
        let mut requests = Vec::new();
        let mut cx = PluginContext {
            editor,
            registry,
            term_size,
            requests: &mut requests,
        };
        let changed = self.slots[idx].load().handle_mouse(mouse, &mut cx);
        Some((changed || !requests.is_empty(), requests))
    }

    /// Draws every loaded plugin, in registration order.
    pub fn render(&self, grid: &mut CellGrid, theme: &UiTheme) {
        for plugin in self.slots.iter().filter_map(Slot::plugin) {
            plugin.render(grid, theme);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use ruvi_core::editor::YankOperator;
    use ruvi_core::registers::{RegisterEntry, RegisterKind};
    use ruvi_modal::{KeyCode, KeyModifiers};

    use super::*;

    type Log = Rc<RefCell<Vec<String>>>;

    struct Probe {
        log: Log,
        focus: bool,
    }

    impl Plugin for Probe {
        fn name(&self) -> &'static str {
            "probe"
        }
        fn on_event(&mut self, event: &PluginEvent, cx: &mut PluginContext<'_>) {
            self.log.borrow_mut().push(format!("{:?}", event.kind()));
            if let PluginEvent::BufWritePost { path, .. } = event {
                cx.request(HostRequest::Message(format!("saved {}", path.display())));
            }
        }
        fn handle_command(&mut self, cmd: &CommandId, cx: &mut PluginContext<'_>) -> bool {
            self.log.borrow_mut().push(cmd.as_str().to_owned());
            match cmd.as_str() {
                "probe.open" => {
                    self.focus = true;
                    true
                }
                "probe.yank" => {
                    cx.request(HostRequest::Yank("x".into()));
                    true
                }
                _ => false,
            }
        }
        fn has_focus(&self) -> bool {
            self.focus
        }
        fn handle_key(&mut self, key: KeyPress, _cx: &mut PluginContext<'_>) {
            if key == KeyPress::new(KeyCode::Esc, KeyModifiers::NONE) {
                self.focus = false;
            }
            self.log.borrow_mut().push(format!("key {key:?}"));
        }
    }

    fn spec(log: &Log, load_on: LoadOn, events: &'static [EventKind]) -> PluginSpec {
        let log = Rc::clone(log);
        PluginSpec {
            name: "probe",
            load_on,
            events,
            command_prefix: Some("probe"),
            factory: Box::new(move || {
                log.borrow_mut().push("loaded".into());
                Box::new(Probe { log, focus: false })
            }),
        }
    }

    fn fixtures() -> (EditorState, KeymapRegistry) {
        (EditorState::new(), KeymapRegistry::new())
    }

    #[test]
    fn lazy_plugin_loads_on_first_subscribed_event_only() {
        let log = Log::default();
        let (editor, registry) = fixtures();
        let mut host = PluginHost::new();
        host.register(spec(&log, LoadOn::Lazy, &[EventKind::BufWritePost]));
        assert!(!host.is_loaded("probe"));
        assert!(host.wants(EventKind::BufWritePost));
        assert!(!host.wants(EventKind::CursorHold));

        // Unsubscribed events neither load nor reach it.
        let reqs = host.emit(&PluginEvent::InsertEnter, &editor, &registry, (80, 24));
        assert!(reqs.is_empty());
        assert!(!host.is_loaded("probe"));

        let saved = PluginEvent::BufWritePost {
            buffer: BufferId(1),
            path: PathBuf::from("/a.rs"),
        };
        let reqs = host.emit(&saved, &editor, &registry, (80, 24));
        assert_eq!(reqs, [HostRequest::Message("saved /a.rs".into())]);
        assert_eq!(*log.borrow(), ["loaded", "BufWritePost"]);
    }

    #[test]
    fn startup_plugin_loads_at_once_and_yank_events_carry_text() {
        let log = Log::default();
        let (editor, registry) = fixtures();
        let mut host = PluginHost::new();
        host.register(spec(&log, LoadOn::Startup, &[EventKind::TextYankPost]));
        assert!(host.is_loaded("probe"));
        let yank = PluginEvent::TextYankPost(YankEvent {
            operator: YankOperator::Yank,
            register: None,
            entry: RegisterEntry {
                text: "hi".into(),
                kind: RegisterKind::Charwise,
                block_width: None,
            },
        });
        host.emit(&yank, &editor, &registry, (80, 24));
        assert_eq!(*log.borrow(), ["loaded", "TextYankPost"]);
    }

    #[test]
    fn commands_route_by_prefix_and_focus_captures_keys() {
        let log = Log::default();
        let (editor, registry) = fixtures();
        let mut host = PluginHost::new();
        host.register(spec(&log, LoadOn::Lazy, &[]));

        let other = CommandId::new("probex.open");
        assert!(
            host.dispatch_command(&other, &editor, &registry, (80, 24))
                .is_none()
        );
        assert!(!host.is_loaded("probe"));

        let yank = CommandId::new("probe.yank");
        let reqs = host.dispatch_command(&yank, &editor, &registry, (80, 24));
        assert_eq!(reqs, Some(vec![HostRequest::Yank("x".into())]));

        assert!(!host.has_focus());
        let key = KeyPress::char('j');
        assert!(host.handle_key(key, &editor, &registry, (80, 24)).is_none());
        host.dispatch_command(&CommandId::new("probe.open"), &editor, &registry, (80, 24));
        assert!(host.has_focus());
        assert_eq!(
            host.handle_key(key, &editor, &registry, (80, 24)),
            Some(vec![])
        );
        host.handle_key(
            KeyPress::new(KeyCode::Esc, KeyModifiers::NONE),
            &editor,
            &registry,
            (80, 24),
        );
        assert!(!host.has_focus());
        assert!(host.get::<Probe>().is_some());
        assert!(host.get_mut::<Probe>().is_some());
        assert!(host.load("probe"));
        assert!(!host.load("missing"));
        assert_eq!(log.borrow()[0], "loaded");
    }
}
