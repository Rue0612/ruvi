//! Recovery copies of unsaved changes (decision 0043, `:help recovery`).
//!
//! While a file has unsaved changes, a copy of its text is kept in Ruvi's data
//! folder. Saving, undoing every change, closing the file or quitting removes
//! it, so a copy that is still there when the file opens was left by a crash.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::SyncSender;
use std::time::{Duration, Instant};

use ropey::Rope;
use ruvi_core::buffer::Buffer;
use ruvi_core::coords::{ByteIdx, CharIdx};
use ruvi_core::editor::{BufferId, EditorState};
use ruvi_core::overlays::{DialogChoice, DialogSnapshot};
use ruvi_core::persistence::{
    RecoveryLiveness, RecoveryRecord, new_recovery_path, read_recovery_record, recovery_copies_of,
    rope_sha256, unix_now_secs,
};
use ruvi_core::tx::{BufferVersion, ChangeSet, Edit, Transaction, TxOrigin};
use ruvi_modal::ModalEngine;

use super::dialog::{DialogOwner, DialogResolution};
use super::recovery_writer::{Job, Snapshot, Writer};
use crate::{AppEvent, RuntimeServices, RuviConfig};

/// Longest time a change waits before its copy is written.
const WRITE_DELAY: Duration = Duration::from_secs(2);

const RECOVER_CHOICE: usize = 0;
const READ_ONLY_CHOICE: usize = 1;
const EDIT_ANYWAY_CHOICE: usize = 2;
const DELETE_CHOICE: usize = 3;

/// The copy that holds a buffer's unsaved changes.
#[derive(Debug)]
struct OwnCopy {
    path: PathBuf,
    target: PathBuf,
    /// The version last written; `None` when this session wrote none yet.
    version: Option<BufferVersion>,
}

/// A copy an earlier session left, waiting for the user's answer.
#[derive(Debug)]
struct LeftCopy {
    buffer: BufferId,
    path: PathBuf,
    record: RecoveryRecord,
    liveness: RecoveryLiveness,
}

/// Keeps the recovery copies in step with the open files.
#[derive(Debug)]
pub(crate) struct Recovery {
    /// Where the copies live; `None` keeps none.
    dir: Option<PathBuf>,
    writer: Writer,
    copies: BTreeMap<BufferId, OwnCopy>,
    /// Each file's text without unsaved changes.
    saved: BTreeMap<BufferId, (BufferVersion, Rope)>,
    /// When to write the changes made since the last copies.
    due: Option<Instant>,
    left: Vec<LeftCopy>,
    /// The copy the open question is about.
    asking: Option<LeftCopy>,
}

impl Recovery {
    pub(crate) const fn new(dir: Option<PathBuf>, events: SyncSender<AppEvent>) -> Self {
        Self {
            dir,
            writer: Writer::new(events),
            copies: BTreeMap::new(),
            saved: BTreeMap::new(),
            due: None,
            left: Vec::new(),
            asking: None,
        }
    }

    /// Time until the next copy has to be written.
    pub(crate) fn wait(&self, now: Instant) -> Option<Duration> {
        self.due.map(|due| due.saturating_duration_since(now))
    }

    /// Removes the copies of files with nothing left to save and, once
    /// [`WRITE_DELAY`] has passed, writes the others. `enabled` is `swapfile`.
    fn sync(&mut self, editor: &EditorState, enabled: bool, now: Instant) {
        let Some(dir) = self.dir.clone() else {
            return;
        };
        self.saved.retain(|id, _| editor.buffer(*id).is_some());
        let writer = &mut self.writer;
        self.copies.retain(|id, copy| {
            let keep = unsaved_file(editor, *id).is_some();
            if !keep {
                writer.send(Job::Remove(copy.path.clone()));
            }
            keep
        });

        let mut changed = Vec::new();
        for id in editor.buffer_ids() {
            let Some((target, buffer)) = unsaved_file(editor, id) else {
                self.note_saved(editor, id);
                continue;
            };
            let written = self.copies.get(&id).is_some_and(|copy| {
                copy.version == Some(buffer.version()) && copy.target == *target
            });
            if enabled && !written {
                changed.push((id, target, buffer));
            }
        }
        if changed.is_empty() {
            self.due = None;
        } else if now >= *self.due.get_or_insert(now + WRITE_DELAY) {
            self.due = None;
            for (id, target, buffer) in changed {
                let cursor = cursor_in(editor, id);
                self.write(&dir, id, target, buffer, cursor);
            }
        }
    }

    fn note_saved(&mut self, editor: &EditorState, id: BufferId) {
        let Some(buffer) = editor.buffer(id).filter(|buffer| !buffer.is_dirty()) else {
            return;
        };
        let version = buffer.version();
        if self
            .saved
            .get(&id)
            .is_none_or(|(known, _)| *known != version)
        {
            self.saved.insert(id, (version, buffer.rope().clone()));
        }
    }

    fn write(&mut self, dir: &Path, id: BufferId, target: &Path, buffer: &Buffer, cursor: CharIdx) {
        let old = self.copies.remove(&id);
        let (path, stale) = match old {
            Some(copy) if copy.target == target => (copy.path, None),
            // The file was renamed: its copy is found by name, so it moves too.
            old => (new_recovery_path(dir, target), old.map(|copy| copy.path)),
        };
        self.writer.send(Job::Write(Snapshot {
            copy: path.clone(),
            target: target.to_path_buf(),
            saved: self.saved.get(&id).map(|(_, text)| text.clone()),
            text: buffer.rope().clone(),
            cursor: cursor.0,
        }));
        if let Some(stale) = stale {
            self.writer.send(Job::Remove(stale));
        }
        self.copies.insert(
            id,
            OwnCopy {
                path,
                target: target.to_path_buf(),
                version: Some(buffer.version()),
            },
        );
    }

    /// Looks for copies of `path`, just opened in `buffer`, to ask about.
    /// Like Neovim, a copy another running Ruvi owns is only named: the
    /// returned message says so.
    pub(crate) fn file_opened(
        &mut self,
        id: BufferId,
        path: &Path,
        buffer: &Buffer,
    ) -> Option<String> {
        let dir = self.dir.as_ref()?;
        let copies = recovery_copies_of(dir, path).unwrap_or_else(|err| {
            log::warn!("cannot look for recovery copies: {err}");
            Vec::new()
        });
        let mut other_ruvi = None;
        let mut newest: Option<LeftCopy> = None;
        for copy in copies {
            if self.copies.values().any(|own| own.path == copy) {
                continue;
            }
            let (record, liveness) = match read_recovery_record(&copy) {
                Ok(read) => read,
                Err(err) => {
                    log::warn!("cannot read the recovery copy {}: {err}", copy.display());
                    continue;
                }
            };
            if let RecoveryLiveness::LiveProcess(pid) = liveness {
                other_ruvi = Some(format!(
                    "Another Ruvi (process {pid}) has unsaved changes in {}",
                    path.display()
                ));
            } else if *buffer.rope() == record.content.as_str() {
                // The file already has this text: there is nothing to recover.
                self.writer.send(Job::Remove(copy));
            } else if newest
                .as_ref()
                .is_none_or(|best| best.record.timestamp_unix_secs < record.timestamp_unix_secs)
            {
                newest = Some(LeftCopy {
                    buffer: id,
                    path: copy,
                    record,
                    liveness,
                });
            }
        }
        self.left.extend(newest);
        other_ruvi
    }

    /// Takes the copy to ask about for the file on screen, if there is one.
    fn next_question(&mut self, editor: &EditorState) -> Option<DialogSnapshot> {
        self.left
            .retain(|copy| editor.buffer(copy.buffer).is_some());
        let active = editor.active_buffer_id();
        let at = self.left.iter().position(|copy| copy.buffer == active)?;
        let copy = self.left.remove(at);
        let dialog = question(&copy, editor.active_buffer(), unix_now_secs());
        self.asking = Some(copy);
        Some(dialog)
    }

    /// Carries out the user's answer. Returns a message for the command line.
    fn answer(&mut self, choice: usize, editor: &mut EditorState) -> Option<String> {
        let left = self.asking.take()?;
        match choice {
            RECOVER_CHOICE => {
                if let Err(err) = recover(&left, editor) {
                    return Some(format!("Cannot recover the changes: {err}"));
                }
                // From here on the copy is this buffer's own, so it stays until
                // the text is saved. One that may belong to a running Ruvi
                // stays as it is.
                if left.liveness == RecoveryLiveness::Stale {
                    let own = OwnCopy {
                        path: left.path,
                        target: left.record.target_path,
                        version: None,
                    };
                    if let Some(replaced) = self.copies.insert(left.buffer, own) {
                        self.writer.send(Job::Remove(replaced.path));
                    }
                }
                Some("Changes recovered. Save to keep them, or press u to go back".to_owned())
            }
            READ_ONLY_CHOICE => {
                editor.buffer_mut(left.buffer)?.set_readonly(true);
                None
            }
            DELETE_CHOICE => {
                self.writer.send(Job::Remove(left.path));
                None
            }
            _ => None,
        }
    }

    /// Ruvi has to end now: writes the changes since the last copies and waits
    /// for the disk.
    pub(crate) fn write_now(&mut self, editor: &EditorState, enabled: bool) {
        let now = Instant::now();
        self.due = Some(now);
        self.sync(editor, enabled, now);
        self.writer.flush();
    }

    /// Ruvi is quitting on purpose: whatever is unsaved was given up.
    pub(crate) fn finish(&mut self) {
        for copy in std::mem::take(&mut self.copies).into_values() {
            self.writer.send(Job::Remove(copy.path));
        }
        self.due = None;
        self.writer.flush();
    }
}

/// The path and text of buffer `id` when it is a file with changes a normal
/// save would write.
pub(super) fn unsaved_file(editor: &EditorState, id: BufferId) -> Option<(&PathBuf, &Buffer)> {
    let buffer = editor.buffer(id)?;
    let partial = buffer.encoding_lossy() || buffer.truncated();
    if !buffer.is_dirty() || partial || editor.is_scratch(id) || editor.is_draft(id) {
        return None;
    }
    Some((buffer.path()?, buffer))
}

fn cursor_in(editor: &EditorState, id: BufferId) -> CharIdx {
    if editor.active_buffer_id() == id {
        editor.cursor()
    } else {
        CharIdx(0)
    }
}

/// Puts the copy's text in its buffer as one change, which `u` undoes.
fn recover(left: &LeftCopy, editor: &mut EditorState) -> Result<(), ruvi_core::tx::TxError> {
    let Some(buffer) = editor.buffer(left.buffer) else {
        return Ok(());
    };
    let everything = Edit::new(
        ByteIdx(0),
        ByteIdx(buffer.len_bytes()),
        left.record.content.as_str(),
    );
    let changes = ChangeSet::single(everything, buffer.rope())?;
    let before = (editor.active_buffer_id() == left.buffer).then(|| editor.cursor());
    let tx = Transaction::new(changes, before, None, None, TxOrigin::User);
    editor.commit_buffer(left.buffer, tx)?;
    if let Some(buffer) = editor.buffer_mut(left.buffer) {
        buffer.hold();
    }
    if before.is_some() {
        editor.set_cursor(CharIdx(left.record.cursor_char));
    }
    Ok(())
}

/// The question about `copy`, whose file now holds the text of `buffer`. The
/// answers are Neovim's; its Quit and Abort are left out, because Ruvi asks
/// once the file is already on screen.
fn question(copy: &LeftCopy, buffer: &Buffer, now_secs: u64) -> DialogSnapshot {
    let path = &copy.record.target_path;
    let name = path.file_name().unwrap_or(path.as_os_str());
    let mut text = vec![format!(
        "Ruvi closed before {} was saved. It kept a copy of the changes from {}.",
        name.to_string_lossy(),
        age(now_secs.saturating_sub(copy.record.timestamp_unix_secs))
    )];
    if copy.record.base_sha256 != rope_sha256(buffer.rope()) {
        text.push("The file on disk has changed since then.".to_owned());
    }
    if copy.liveness == RecoveryLiveness::Unknown {
        text.push("Another Ruvi may still have this file open.".to_owned());
    }
    DialogSnapshot::new(
        "Recover unsaved changes?",
        text,
        vec![
            DialogChoice::new("Recover", Some('r')),
            DialogChoice::new("Open read-only", Some('o')),
            DialogChoice::new("Edit anyway", Some('e')),
            // No letter: a key typed too early must not lose the changes.
            DialogChoice::new("Delete the copy", None),
        ],
        EDIT_ANYWAY_CHOICE,
    )
}

/// How long ago, in the largest whole unit.
pub(crate) fn age(secs: u64) -> String {
    const MINUTE: u64 = 60;
    const HOUR: u64 = 60 * MINUTE;
    const DAY: u64 = 24 * HOUR;
    let (count, unit) = match secs {
        0..MINUTE => return "less than a minute ago".to_owned(),
        MINUTE..HOUR => (secs / MINUTE, "minute"),
        HOUR..DAY => (secs / HOUR, "hour"),
        _ => (secs / DAY, "day"),
    };
    let plural = if count == 1 { "" } else { "s" };
    format!("{count} {unit}{plural} ago")
}

/// Keeps the copies up to date and asks about one an earlier session left,
/// when a question may open ([`super::questions::may_open`]). Returns `true` when the screen
/// needs a redraw.
pub(crate) fn tick(
    editor: &mut EditorState,
    modal: &ModalEngine,
    config: &RuviConfig,
    services: &mut RuntimeServices,
) -> bool {
    services
        .recovery
        .sync(editor, config.swapfile, Instant::now());
    if !super::questions::may_open(editor, modal, services) {
        return false;
    }
    let Some(dialog) = services.recovery.next_question(editor) else {
        return false;
    };
    let asked = services
        .dialog
        .open_host_question(editor, DialogOwner::Recovery, dialog);
    if asked {
        services.questions.opened(Instant::now());
    }
    asked
}

/// Handles the user's answer to the recovery question.
pub(crate) fn answer(
    resolution: DialogResolution,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    services: &mut RuntimeServices,
) {
    let choice = match resolution {
        DialogResolution::Chosen(index) => index,
        DialogResolution::Cancelled { fallback_choice } => fallback_choice,
    };
    if let Some(message) = services.recovery.answer(choice, editor) {
        modal.set_status_message(Some(message));
    }
}

#[cfg(test)]
#[path = "recovery_tests.rs"]
mod tests;
