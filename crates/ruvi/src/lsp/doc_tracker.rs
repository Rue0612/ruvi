//! Tracks which open buffers have been announced to language servers and plans
//! `didOpen` / `didChange` / `didSave` / `didClose` events.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use ruvi_core::buffer::Buffer;
use ruvi_core::editor::{BufferId, EditorState};
use ruvi_core::statusline::guess_filetype;
use ruvi_core::tx::BufferVersion;
use ruvi_protocols::lsp::sync::{DocUpdate, SyncCommand};

/// What the servers last heard about one buffer.
#[derive(Debug)]
pub(super) struct Doc {
    pub(super) path: PathBuf,
    language: String,
    /// Buffer version the servers have.
    version: BufferVersion,
}

/// Plans the events that bring the servers up to date with the buffers.
#[derive(Debug, Default)]
pub struct DocTracker {
    pub(super) docs: BTreeMap<BufferId, Doc>,
}

impl DocTracker {
    /// The buffer of the file at `path`.
    pub(super) fn buffer_of(&self, path: &Path) -> Option<BufferId> {
        let (id, _) = self.docs.iter().find(|(_, doc)| doc.path == path)?;
        Some(*id)
    }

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

    /// Forgets every file, so the next [`poll`](Self::poll) announces them
    /// all again (the installed servers changed).
    pub fn forget_all(&mut self) {
        self.docs.clear();
    }

    /// Forgets the files under `root`, so the next [`poll`](Self::poll)
    /// announces them again (their servers could not start before).
    pub fn forget_under(&mut self, root: &Path) {
        self.docs.retain(|_, doc| {
            let path = std::path::absolute(&doc.path);
            !path.as_ref().unwrap_or(&doc.path).starts_with(root)
        });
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
