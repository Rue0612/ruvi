//! The app events that work on packages sends: a sync, and a change on disk.

use crate::*;

/// Event mapping table used by [`packages::spawn_sync`].
pub(crate) type AppSyncEvents = packages::SyncEvents<
    AppEvent,
    fn(Vec<String>) -> AppEvent,
    fn(String) -> AppEvent,
    fn(ruvi_protocols::lsp::progress::ProgressEvent) -> AppEvent,
>;

/// The event mappings [`packages::spawn_sync`] uses for the main event loop.
pub(crate) fn sync_events() -> AppSyncEvents {
    packages::SyncEvents {
        grammars: AppEvent::GrammarsChanged,
        servers: AppEvent::ServersChanged,
        plugins: AppEvent::PluginsInstalled,
        message: AppEvent::StatusMessage,
        progress: AppEvent::Progress,
    }
}

/// What the editor does after packages of `kind` changed on disk.
pub(crate) fn packages_changed_event(kind: ruvi_core::packages::manager::Kind) -> AppEvent {
    use ruvi_core::packages::manager::Kind;
    match kind {
        Kind::Grammar => AppEvent::GrammarsChanged,
        Kind::Server => AppEvent::ServersChanged,
        Kind::Plugin => AppEvent::Redraw,
    }
}
