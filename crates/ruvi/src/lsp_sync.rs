//! Tells language servers which files are open and what changed in them.
//!
//! [`DocTracker`] compares the editor's buffers with what the servers last
//! heard and plans the `didOpen` / `didChange` / `didSave` / `didClose`
//! events ([`SyncCommand`]). [`LspSync`] sends them to the background sync
//! thread, which owns the servers; the editor never waits for one. The
//! thread starts after the first frame and builds its server list (catalog
//! and `$PATH` probing) off the main thread, so cold start is unchanged.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ruvi_core::buffer::Buffer;
use ruvi_core::editor::{BufferId, EditorState};
use ruvi_core::packages::servers::{ServerSpec, locate_server};
use ruvi_core::statusline::guess_filetype;
use ruvi_core::tx::BufferVersion;
use ruvi_protocols::lsp::manager::{ServerDefinition, WorkspaceTrust};
use ruvi_protocols::lsp::sync::{DocUpdate, Setup, SyncCommand, SyncHandle};
use ruvi_protocols::lsp::{ServerCommand, lsp_types};

use crate::config::{TrustedRoots, XdgPaths};
use crate::servers::load_catalog;

/// What the servers last heard about one buffer.
#[derive(Debug)]
struct Doc {
    path: PathBuf,
    language: String,
    /// Buffer version the servers have.
    version: BufferVersion,
}

/// Plans the events that bring the servers up to date with the buffers.
#[derive(Debug, Default)]
pub struct DocTracker {
    docs: BTreeMap<BufferId, Doc>,
}

impl DocTracker {
    /// Events for everything that changed since the last call.
    pub fn poll(&mut self, editor: &EditorState) -> Vec<SyncCommand> {
        let mut out = Vec::new();

        let gone: Vec<BufferId> = self
            .docs
            .keys()
            .copied()
            .filter(|id| editor.buffer(*id).is_none_or(|b| b.path().is_none()))
            .collect();
        for id in gone {
            if let Some(doc) = self.docs.remove(&id) {
                out.push(SyncCommand::Close { path: doc.path });
            }
        }

        for id in editor.buffer_ids() {
            let Some(buf) = editor.buffer(id) else {
                continue;
            };
            let Some(path) = buf.path() else { continue };
            let language = language_of(buf, path);
            let version = buf.version();
            match self.docs.get_mut(&id) {
                Some(doc) if doc.path == *path && doc.language == language => {
                    if doc.version != version {
                        out.push(SyncCommand::Change {
                            path: path.clone(),
                            version,
                            update: update_since(buf, doc.version),
                        });
                        doc.version = version;
                    }
                }
                known => {
                    if let Some(doc) = known {
                        // Renamed (`:saveas`) or a new filetype: reopen.
                        out.push(SyncCommand::Close {
                            path: doc.path.clone(),
                        });
                    }
                    let Some(language) = language_nonempty(language) else {
                        self.docs.remove(&id);
                        continue;
                    };
                    out.push(SyncCommand::Open {
                        path: path.clone(),
                        language: language.clone(),
                        version,
                        text: buf.rope().clone(),
                    });
                    self.docs.insert(
                        id,
                        Doc {
                            path: path.clone(),
                            language,
                            version,
                        },
                    );
                }
            }
        }
        out
    }

    /// Events for a buffer that was just written: pending changes, then `didSave`.
    pub fn saved(&mut self, editor: &EditorState, id: BufferId) -> Vec<SyncCommand> {
        let mut out = self.poll(editor);
        if let (Some(doc), Some(buf)) = (self.docs.get(&id), editor.buffer(id)) {
            out.push(SyncCommand::Save {
                path: doc.path.clone(),
                text: buf.rope().clone(),
            });
        }
        out
    }
}

fn language_of(buf: &Buffer, path: &Path) -> String {
    buf.filetype()
        .map(str::to_owned)
        .or_else(|| guess_filetype(path))
        .unwrap_or_default()
}

fn language_nonempty(language: String) -> Option<String> {
    (!language.is_empty()).then_some(language)
}

/// The edits since `from`, or the whole text when the history does not reach back.
fn update_since(buf: &Buffer, from: BufferVersion) -> DocUpdate {
    buf.changes_since(from).map_or_else(
        || DocUpdate::Full(buf.rope().clone()),
        |changes| DocUpdate::Incremental(changes.cloned().collect()),
    )
}

/// The tracker plus the thread that talks to the servers.
#[derive(Debug)]
pub struct LspSync {
    tracker: DocTracker,
    handle: SyncHandle,
}

impl LspSync {
    /// Starts the sync thread. `None` when it cannot start.
    #[must_use]
    pub fn start(paths: XdgPaths, trusted: TrustedRoots) -> Option<Self> {
        let setup: Setup = Box::new(move || {
            let trust: Arc<dyn WorkspaceTrust> =
                Arc::new(move |root: &Path| trusted.is_trusted(root));
            (definitions(&paths), trust)
        });
        Some(Self {
            tracker: DocTracker::default(),
            handle: SyncHandle::spawn(setup)?,
        })
    }

    /// Sends what changed in the buffers since the last call.
    pub fn sync(&mut self, editor: &EditorState) {
        for command in self.tracker.poll(editor) {
            self.handle.send(command);
        }
    }

    /// Sends pending changes and `didSave` for a buffer that was written.
    pub fn saved(&mut self, editor: &EditorState, id: BufferId) {
        for command in self.tracker.saved(editor, id) {
            self.handle.send(command);
        }
    }

    /// Stops the servers (waits briefly for them to exit).
    pub fn shutdown(self) {
        self.handle.shutdown();
    }
}

/// Server definitions for every catalog server that is installed.
fn definitions(paths: &XdgPaths) -> Vec<ServerDefinition> {
    let catalog = load_catalog(paths, &mut std::io::sink());
    let servers_dir = paths.servers_dir();
    catalog
        .iter()
        .filter_map(|spec| definition(spec, &servers_dir))
        .collect()
}

fn definition(spec: &ServerSpec, servers_dir: &Path) -> Option<ServerDefinition> {
    let location = locate_server(spec, servers_dir, &[])?;
    Some(ServerDefinition {
        name: spec.name.clone(),
        command: ServerCommand {
            program: location.path().to_path_buf(),
            args: spec.args().to_vec(),
        },
        languages: spec.languages.clone(),
        root_markers: spec.root_markers.clone(),
        initialization_options: spec.init_options.as_ref().and_then(table_to_json),
        settings: spec.settings.as_ref().and_then(table_to_json),
    })
}

fn table_to_json(table: &toml::Table) -> Option<lsp_types::LSPAny> {
    serde_json::to_value(table).ok()
}

#[cfg(test)]
mod tests {
    use ruvi_core::coords::ByteIdx;
    use ruvi_core::editor::{EditorState, MemoryClipboard};
    use ruvi_core::tx::{ChangeSet, Edit, Transaction, TxOrigin};

    use super::*;

    fn editor() -> EditorState {
        EditorState::with_options(Default::default(), Box::new(MemoryClipboard::new()))
    }

    fn type_text(editor: &mut EditorState, id: BufferId, at: usize, text: &str) {
        let buf = editor.buffer_mut(id).unwrap();
        let changes =
            ChangeSet::from_edits(vec![Edit::new(ByteIdx(at), ByteIdx(at), text)], buf.rope())
                .unwrap();
        buf.commit(Transaction::new(changes, None, None, None, TxOrigin::User))
            .unwrap();
    }

    #[test]
    fn open_change_save_and_close_follow_the_buffers() {
        let mut ed = editor();
        let mut tracker = DocTracker::default();
        let path = PathBuf::from("/work/a.rs");
        let id = ed.open_text("fn a() {}\n", Some(path.clone()));

        let cmds = tracker.poll(&ed);
        assert!(
            matches!(&cmds[..], [SyncCommand::Open { path: p, language, .. }] if *p == path && language == "rust"),
            "{cmds:?}"
        );
        assert!(tracker.poll(&ed).is_empty(), "nothing changed");

        type_text(&mut ed, id, 0, "// hi\n");
        type_text(&mut ed, id, 0, "// ho\n");
        let cmds = tracker.poll(&ed);
        assert!(
            matches!(&cmds[..], [SyncCommand::Change { update: DocUpdate::Incremental(c), .. }] if c.len() == 2),
            "two edits in one burst become one didChange: {cmds:?}"
        );

        let cmds = tracker.saved(&ed, id);
        assert!(matches!(&cmds[..], [SyncCommand::Save { .. }]), "{cmds:?}");

        ed.buffer_mut(id)
            .unwrap()
            .set_path(Some(PathBuf::from("/work/b.rs")));
        let cmds = tracker.poll(&ed);
        assert!(
            matches!(&cmds[..], [SyncCommand::Close { path: old }, SyncCommand::Open { path: new, .. }]
                if old == &path && new == &PathBuf::from("/work/b.rs")),
            "{cmds:?}"
        );

        ed.buffer_mut(id).unwrap().set_path(None);
        assert!(matches!(
            &tracker.poll(&ed)[..],
            [SyncCommand::Close { .. }]
        ));
    }

    #[test]
    fn a_long_burst_falls_back_to_the_full_text() {
        let mut ed = editor();
        let mut tracker = DocTracker::default();
        let id = ed.open_text("x\n", Some(PathBuf::from("/work/a.lua")));
        tracker.poll(&ed);
        for _ in 0..70 {
            type_text(&mut ed, id, 0, "y");
        }
        let cmds = tracker.poll(&ed);
        assert!(
            matches!(&cmds[..], [SyncCommand::Change { update: DocUpdate::Full(t), .. }] if t.len_chars() == 72),
            "{cmds:?}"
        );
    }

    #[test]
    fn files_without_a_filetype_are_not_synced() {
        let mut ed = editor();
        let mut tracker = DocTracker::default();
        ed.open_text("data", Some(PathBuf::from("/work/LICENSE")));
        ed.open_text("scratch", None);
        assert!(tracker.poll(&ed).is_empty());
    }
}
