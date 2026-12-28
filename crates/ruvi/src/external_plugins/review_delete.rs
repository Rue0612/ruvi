//! Deleting a file through a review (decision 0029): what may be proposed,
//! and moving what the user accepted to the trash when they finish. A file
//! that is not what the review showed always stays.

use std::fs;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};

use ruvi_core::editor::{BufferId, EditorState};
use ruvi_core::git_internals::is_git_internal;
use ruvi_core::io;
use ruvi_core::review::{ReviewFile, ReviewSession};
use ruvi_core::sandbox::metadata_without_links;
use ruvi_protocols::jsonrpc::ResponseError;
use ruvi_protocols::plugin::{PERMISSION_DENIED, ReviewFileChange};

use super::super::host_ui::PluginUi;
use super::super::invalid;
use super::super::roots::{Root, lead};
use super::apply::{name, refusal};
use super::{PluginReviews, check_version, req_failed, resolve_checked_path, stale};
use crate::features::file_tree::{OsTrashBackend, TrashBackend as _};

/// Follows the name of a file with changes that are only in a buffer.
const UNSAVED: &str = "has unsaved changes";

/// How long Git may take for all the files of a review. The user waits.
pub(super) const LIMIT: Duration = Duration::from_secs(10);

/// How a file goes to the trash.
#[derive(Clone, Copy, Debug)]
pub(super) struct Trash(pub(super) fn(&Path) -> Result<(), String>);

impl Default for Trash {
    /// The system's trash, as `d` in the file tree.
    fn default() -> Self {
        Self(|path| OsTrashBackend.trash(path))
    }
}

/// The review of `change`, which deletes a file.
///
/// # Errors
/// When it is not the plain deletion of a file in `roots` that the user has
/// no unsaved changes of.
pub(super) fn prepare(
    idx: usize,
    change: &ReviewFileChange,
    editor: &EditorState,
    roots: &[Root],
) -> Result<ReviewFile, ResponseError> {
    let plain = change.edits.is_empty() && change.buffer.is_none();
    let Some(raw) = change.path.as_deref().filter(|_| plain) else {
        return Err(invalid(format!(
            "change {idx}: a deletion has a `path`, and no `buffer` or `edits`"
        )));
    };
    let path = resolve_checked_path(raw, roots)?;
    if !names_directly(raw, &path, roots) {
        let msg = format!("`{raw}` goes through a link or `..`: a review can't delete it");
        return Err(ResponseError::new(PERMISSION_DENIED, msg));
    }
    if !metadata_without_links(&path).is_ok_and(|meta| meta.is_file()) {
        return Err(invalid(format!("change {idx}: `{raw}` is not a file")));
    }
    // By the rules for a plugin's path: this can be asked again and again.
    let leads = |own: &Path| Some(lead(&std::path::absolute(own).ok()?, roots)?.real);
    for id in open_at(editor, &path, leads) {
        let Some(buf) = editor.buffer(id) else {
            continue;
        };
        if buf.is_dirty() {
            return Err(stale(format!("change {idx}: `{raw}` {UNSAVED}")));
        }
        check_version(id, buf, change.version)?;
    }
    let on_disk = io::load_real_file(&path).map_err(|err| req_failed(err.for_plugin()))?;
    Ok(ReviewFile::deletion_of(path, &on_disk))
}

/// Whether `raw`, which leads to `resolved`, has no link under its root. What
/// a link leads to is not what the plugin named.
fn names_directly(raw: &str, resolved: &Path, roots: &[Root]) -> bool {
    let Some(first) = roots.first() else {
        return false;
    };
    let named = first.real().join(raw);
    roots.iter().any(|root| {
        root.strip(&named).is_some_and(|inside| {
            let mut parts = inside.components();
            parts.all(|part| matches!(part, Component::Normal(_)))
                && root.real().join(inside) == resolved
        })
    })
}

/// The buffers that hold the file at `path`, a path without links, or whose
/// own path `leads` there now.
fn open_at(
    editor: &EditorState,
    path: &Path,
    leads: impl Fn(&Path) -> Option<PathBuf>,
) -> Vec<BufferId> {
    let is_it = |id: &BufferId| {
        editor.buffer(*id).is_some_and(|buf| {
            let named = |own: &PathBuf| own == path || leads(own).as_deref() == Some(path);
            buf.holds_file(path) || buf.path().is_some_and(named)
        })
    };
    editor.buffer_ids().filter(is_it).collect()
}

/// Where `path` leads, for when the user finishes the review.
fn resolved(path: &Path) -> Option<PathBuf> {
    fs::canonicalize(path).ok()
}

/// Why file `index` of `session`, whose deletion was accepted, has to stay.
/// Git is not waited for after `deadline`.
pub(super) fn blocked(
    session: &ReviewSession,
    index: usize,
    editor: &EditorState,
    deadline: Instant,
) -> Option<String> {
    let file = &session.files[index];
    if !file.is_going() {
        return None;
    }
    let unsaved = |id: &BufferId| {
        editor
            .buffer(*id)
            .is_some_and(ruvi_core::buffer::Buffer::is_dirty)
    };
    if open_at(editor, &file.path, resolved).iter().any(unsaved) {
        return Some(UNSAVED.to_owned());
    }
    // Checked when it was proposed, but its folder can be another one now.
    if is_git_internal(&file.path) {
        return Some("belongs to Git: a review can't change it".to_owned());
    }
    // Two names of one file, as when only their case differs and the disk
    // ignores it: deleting one would delete the other's text.
    let real = fs::canonicalize(&file.path).ok();
    let mut others = session.files.iter().enumerate();
    let twin = others.find(|(i, other)| {
        *i != index && real.is_some() && fs::canonicalize(&other.path).ok() == real
    });
    if let Some((_, twin)) = twin {
        return Some(format!("is the same file as {}", name(session, &twin.path)));
    }
    let held = file
        .deletion
        .map(|deletion| deletion.check(&file.path, deadline));
    held?.err().map(|why| why.to_string())
}

/// Moves each file whose deletion the user accepted to the trash and closes
/// it. Each is checked again right before; what goes is still whole in the
/// trash.
///
/// # Errors
/// `STALE_VERSION` at the first file that has to stay. The ones before it
/// are gone, and finishing again takes them as done.
pub(super) fn trash_accepted(
    session: &mut ReviewSession,
    Trash(trash): Trash,
    editor: &mut EditorState,
    trashed: &mut Vec<PathBuf>,
) -> Result<(), ResponseError> {
    let mut gone = Vec::new();
    let deadline = Instant::now() + LIMIT;
    for index in 0..session.files.len() {
        if !session.files[index].is_going() {
            continue;
        }
        let path = session.files[index].path.clone();
        let open = open_at(editor, &path, resolved);
        let failed = blocked(session, index, editor, deadline).or_else(|| {
            let why = trash(&path).err()?;
            Some(format!("can't go to the trash ({why})"))
        });
        let file = name(session, &path);
        if let Some(why) = failed {
            let mut err = refusal(session, &[format!("{file} {why}")]);
            if !gone.is_empty() {
                err.message.push_str("; already in the trash: ");
                err.message.push_str(&gone.join(", "));
            }
            return Err(err);
        }
        if let Some(deletion) = &mut session.files[index].deletion {
            deletion.done = true;
        }
        for id in open {
            editor.close_file(id);
        }
        gone.push(file);
        trashed.push(path);
    }
    Ok(())
}

/// The files of `session` that go to the trash when it finishes, from the
/// project's root.
pub(crate) fn going_files(session: &ReviewSession) -> Vec<String> {
    let going = session.files.iter().filter(|file| file.is_going());
    going.map(|file| name(session, &file.path)).collect()
}

impl PluginReviews {
    /// Whether file `file` of review `id` is to be deleted.
    pub(crate) fn deletes(&self, id: u64, file: usize) -> bool {
        let session = self.store.sessions().iter().find(|s| s.id == id);
        session
            .and_then(|s| s.files.get(file))
            .is_some_and(ReviewFile::deletes)
    }
}

impl PluginUi {
    /// The buffers whose file reviews wrote since the last call.
    pub(crate) fn take_saved(&mut self) -> Vec<BufferId> {
        self.reviews.take_saved()
    }

    /// The files that reviews moved to the trash since the last call.
    pub(crate) fn take_trashed(&mut self) -> Vec<PathBuf> {
        std::mem::take(&mut self.reviews.trashed)
    }
}

#[cfg(test)]
#[path = "review_delete_tests.rs"]
mod tests;
