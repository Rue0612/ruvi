//! `review/undone`: whether the code of a finished review is still in the
//! user's files, since they can undo it, redo it or close a file unsaved
//! (decision 0050).

use std::collections::BTreeMap;

use ruvi_core::editor::{BufferId, EditorState};
use ruvi_protocols::plugin::{
    BufferRef, ReviewAppliedFile, ReviewId, ReviewUndoneFile, ReviewUndoneParams,
};

use super::PluginReviews;

/// The accepted code of one file of a finished review.
#[derive(Clone, Debug)]
pub(super) struct AcceptedFile {
    pub(super) plugin: String,
    review: u64,
    path: String,
    buffer: BufferId,
    /// The change that brought the code ([`ruvi_core::buffer::Buffer::last_change`]).
    change: u64,
    /// [`ruvi_core::buffer::Buffer::reloads`] at that change.
    reloads: u64,
    /// Whether the user's files have the code, as the plugin knows it.
    held: bool,
    /// Whether the file on disk has it: closing the buffer goes back to that.
    on_disk: bool,
}

impl AcceptedFile {
    /// Whether the user's files have the code now, and whether that can
    /// still change.
    fn look(&mut self, editor: &EditorState) -> (bool, bool) {
        let Some(buf) = editor.buffer(self.buffer) else {
            return (self.on_disk, false);
        };
        if buf.reloads() != self.reloads {
            // The file was read from the disk again.
            return (self.on_disk, false);
        }
        let Some(held) = buf.holds_change(self.change) else {
            // The user undid it and typed something else.
            self.on_disk &= buf.is_dirty();
            return (false, self.on_disk);
        };
        if !buf.is_dirty() {
            self.on_disk = held;
        }
        (held, true)
    }
}

impl PluginReviews {
    /// Follows the code of review `review` that was just `applied`.
    pub(super) fn follow_accepted(
        &mut self,
        plugin: &str,
        review: u64,
        applied: &[ReviewAppliedFile],
        editor: &EditorState,
    ) {
        for file in applied.iter().filter(|file| file.accepted_hunks > 0) {
            let open = file.buffer.map(|b| BufferId(b.0));
            let Some((id, buf)) = open.and_then(|id| Some((id, editor.buffer(id)?))) else {
                continue;
            };
            let change = buf.last_change();
            if buf.holds_change(change) != Some(true) {
                continue;
            }
            self.accepted.push(AcceptedFile {
                plugin: plugin.to_owned(),
                review,
                path: file.path.clone().unwrap_or_default(),
                buffer: id,
                change,
                reloads: buf.reloads(),
                held: true,
                on_disk: !buf.is_dirty(),
            });
        }
    }

    /// The plugins whose accepted code is followed.
    pub(crate) fn accepted_owners(&self) -> impl Iterator<Item = &str> {
        self.accepted.iter().map(|file| file.plugin.as_str())
    }

    /// The `review/undone` of each review whose accepted code left the
    /// user's files or came back since the last call, with its plugin.
    pub(crate) fn take_undone(
        &mut self,
        editor: &EditorState,
    ) -> impl Iterator<Item = (String, ReviewUndoneParams)> + use<> {
        let mut undone: BTreeMap<u64, (String, Vec<ReviewUndoneFile>)> = BTreeMap::new();
        self.accepted.retain_mut(|file| {
            let (held, follow) = file.look(editor);
            if std::mem::replace(&mut file.held, held) != held {
                let of_review = undone.entry(file.review);
                let (_, files) = of_review.or_insert_with(|| (file.plugin.clone(), Vec::new()));
                files.push(ReviewUndoneFile {
                    path: file.path.clone(),
                    buffer: editor.buffer(file.buffer).map(|_| BufferRef(file.buffer.0)),
                    undone: !held,
                });
            }
            follow
        });
        undone.into_iter().map(|(review, (plugin, files))| {
            let review = ReviewId(review);
            (plugin, ReviewUndoneParams { review, files })
        })
    }
}

#[cfg(test)]
#[path = "review_undone_tests.rs"]
mod tests;
