//! Applying a finished review: every file's accepted hunks, checked against
//! what the review was proposed for, as one undoable change per file, and
//! saved (decisions 0039 and 0063).

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::Instant;

use ruvi_core::buffer::Buffer;
use ruvi_core::coords::ByteIdx;
use ruvi_core::disk_base::{DiskBase, DiskBaseError};
use ruvi_core::editor::{BufferId, EditorState};
use ruvi_core::git_internals::is_git_internal;
use ruvi_core::review::{HunkDecision, ReviewFile, ReviewSession};
use ruvi_core::tx::{ChangeSet, Edit, TxOrigin};
use ruvi_protocols::jsonrpc::ResponseError;
use ruvi_protocols::plugin::{BufferRef, RejectionReason, ReviewAppliedFile};

use super::super::editor::commit;
use super::super::pull_read::ONLY_READ;
use super::super::review_list::{OPEN_ELSEWHERE, is_open_elsewhere};
use super::{check_version, delete, find_open_buffer_by_path, req_failed, stale};

/// Told when a review that continues a pull request can't be sent.
const ONLY_PULL_REQUEST: &str = "it continues a pull request, so it can only go there \
                                 (`:help review-pull-request`)";

pub(super) struct FileApplyPlan {
    path: PathBuf,
    buffer: Option<BufferId>,
    /// What the file must still hold on disk to be written. `None` when
    /// there is nothing to write, or it is written already.
    disk: Option<DiskBase>,
    final_text: String,
    accepted_hunks: usize,
    rejected_hunks: usize,
    reasons: Vec<RejectionReason>,
}

/// Plans every file of `session`, writing nothing.
///
/// # Errors
/// `STALE_VERSION`, naming the files, when one with accepted hunks is no
/// longer what the review was proposed for.
pub(super) fn plan_apply(
    session: &ReviewSession,
    editor: &EditorState,
) -> Result<Vec<FileApplyPlan>, ResponseError> {
    if session.read_only {
        return Err(req_failed(ONLY_READ));
    }
    if session
        .files
        .iter()
        .any(|f| f.given_base && f.hunk_counts().0 > 0)
    {
        // The user's folder lacks what these changes are made on.
        return Err(req_failed(ONLY_PULL_REQUEST));
    }
    let mut plans = Vec::with_capacity(session.files.len());
    let mut changed = Vec::new();
    let deadline = Instant::now() + delete::LIMIT;
    for (index, file) in session.files.iter().enumerate() {
        let (accepted_hunks, rej, pend) = file.hunk_counts();
        let mut plan = FileApplyPlan {
            path: file.path.clone(),
            buffer: file.buffer,
            disk: None,
            final_text: file.reconstruct_final_text(),
            accepted_hunks,
            rejected_hunks: rej + pend,
            reasons: rejection_reasons(file),
        };
        if file.deletes() {
            let why = delete::blocked(session, index, editor, deadline);
            changed.extend(why.map(|why| format!("{} {why}", name(session, &file.path))));
        } else if accepted_hunks > 0
            && session.list.is_some()
            && is_open_elsewhere(&file.path, editor)
        {
            changed.push(format!("{} {OPEN_ELSEWHERE}", name(session, &file.path)));
        } else if accepted_hunks > 0
            && let Err(why) = plan_file(&mut plan, session, file, editor)?
        {
            changed.push(format!("{} {why}", name(session, &file.path)));
        }
        plans.push(plan);
    }
    if changed.is_empty() {
        return Ok(plans);
    }
    Err(refusal(session, &changed))
}

/// Finds what `plan` changes, a buffer or a file on disk, and whether the
/// file may be written.
///
/// # Errors
/// `STALE_VERSION` when the text is no longer what `file` was proposed for.
fn plan_file(
    plan: &mut FileApplyPlan,
    session: &ReviewSession,
    file: &ReviewFile,
    editor: &EditorState,
) -> Result<Result<(), DiskBaseError>, ResponseError> {
    plan.buffer = open_buffer(file, editor);
    let Some(id) = plan.buffer else {
        plan.disk = file.disk;
        let base = file
            .disk
            .ok_or_else(|| stale(format!("{} was never read", name(session, &file.path))))?;
        return Ok(base.check(&file.path));
    };
    let buf = editor
        .buffer(id)
        .ok_or_else(|| stale(format!("buffer {} closed during review", id.0)))?;
    let base = file.disk.map(|_| DiskBase::of(buf));
    // An earlier try to finish wrote it.
    if *buf.rope() == plan.final_text
        && !buf.is_dirty()
        && base.is_some_and(|base| base.check(&file.path).is_ok())
    {
        return Ok(Ok(()));
    }
    if file.buffer.is_some() {
        check_version(id, buf, file.base_version)?;
    } else if *buf.rope() != file.before_text() {
        return Err(stale(format!(
            "{} was modified during review",
            name(session, &file.path)
        )));
    }
    plan.disk = base;
    Ok(base.map_or(Ok(()), |base| base.check(&file.path)))
}

/// The buffer that `file` changes: the one it was proposed for, or one the
/// user opened since.
fn open_buffer(file: &ReviewFile, editor: &EditorState) -> Option<BufferId> {
    file.buffer.or_else(|| {
        let id = find_open_buffer_by_path(editor, &file.path)?;
        // Nobody saw it, so it may be older than the file. It counts only
        // with the text that an earlier try to finish wrote.
        let written = || {
            editor.buffer(id).is_some_and(|buf| {
                *buf.rope() == file.reconstruct_final_text()
                    && DiskBase::of(buf).check(&file.path).is_ok()
            })
        };
        (!editor.is_untouched(id) || written()).then_some(id)
    })
}

/// The files of `session` that hold unsaved changes of the user, which are
/// saved with the accepted ones, from the project's root.
pub(crate) fn unsaved_files(session: &ReviewSession, editor: &EditorState) -> Vec<String> {
    let written =
        |file: &&ReviewFile| file.disk.is_some() && !file.deletes() && file.hunk_counts().0 > 0;
    let unsaved = |file: &&ReviewFile| {
        let buf = open_buffer(file, editor).and_then(|id| editor.buffer(id));
        buf.is_some_and(Buffer::is_dirty)
    };
    let files = session.files.iter().filter(written).filter(unsaved);
    files.map(|file| name(session, &file.path)).collect()
}

/// Applies and saves the accepted hunks of every file; `plans` then name the
/// buffer of each, and `saved` has those that were written.
///
/// # Errors
/// `STALE_VERSION` at the first file that can't be saved. The ones before
/// it stay saved, and planning again takes them as done.
pub(super) fn save_accepted(
    plans: &mut [FileApplyPlan],
    session: &ReviewSession,
    editor: &mut EditorState,
    saved: &mut Vec<BufferId>,
) -> Result<(), ResponseError> {
    let mut done = Vec::new();
    for index in 0..plans.len() {
        let plan = &mut plans[index];
        let Some(base) = plan.disk.take() else {
            continue;
        };
        let file = name(session, &plan.path);
        match save_one(plan, &base, editor) {
            Ok(id) => {
                plan.buffer = Some(id);
                saved.push(id);
            }
            Err(why) => {
                let mut err = refusal(session, &[format!("{file} {why}")]);
                let left = plans[index..].iter().filter(|plan| plan.disk.is_some());
                let left: Vec<_> = left.map(|plan| name(session, &plan.path)).collect();
                for (what, files) in [("already applied", &done), ("not applied yet", &left)] {
                    if !files.is_empty() {
                        let _ = write!(err.message, "; {what}: {}", files.join(", "));
                    }
                }
                return Err(err);
            }
        }
        done.push(file);
    }
    Ok(())
}

/// Saves `plan` over `base`, then makes it one undoable change of the file's
/// buffer, a hidden one when the file isn't open. The disk comes first: when
/// it refuses, an open file is still as the user left it.
fn save_one(
    plan: &FileApplyPlan,
    base: &DiskBase,
    editor: &mut EditorState,
) -> Result<BufferId, String> {
    let text = |err: DiskBaseError| err.to_string();
    base.check(&plan.path).map_err(text)?;
    // Checked when it was proposed, but its folder can be another one now.
    if is_git_internal(&plan.path) {
        return Err("belongs to Git: a review can't change it".to_owned());
    }
    let open: Vec<BufferId> = editor.buffer_ids().collect();
    let id = match plan
        .buffer
        .or_else(|| find_open_buffer_by_path(editor, &plan.path))
    {
        Some(id) if plan.buffer.is_some() => id,
        // Unseen, and maybe older than the file it is about to write.
        Some(id) => {
            editor
                .reload_same_file(id)
                .map_err(|err| text(err.into()))?;
            id
        }
        None => editor
            .open_real_file_hidden(&plan.path)
            .map_err(|err| text(err.into()))?,
    };
    let saved = write_and_commit(plan, base, id, editor);
    if saved.is_err() && !open.contains(&id) {
        let _ = editor.delete_buffer(id, true);
    }
    saved.map(|()| id)
}

fn write_and_commit(
    plan: &FileApplyPlan,
    base: &DiskBase,
    id: BufferId,
    editor: &mut EditorState,
) -> Result<(), String> {
    let buf = editor.buffer(id).ok_or("closed")?;
    let changes = build_single_changeset(buf, &plan.final_text).map_err(|err| err.message)?;
    let saved = base
        .save(buf, &plan.final_text, &plan.path)
        .map_err(|err| err.to_string())?;
    commit(editor, id, changes, TxOrigin::External, None).map_err(|err| err.message)?;
    if let Some(buf) = editor.buffer_mut(id) {
        saved.mark(buf);
    }
    Ok(())
}

/// `path` as the user knows it: from the project's folder.
pub(super) fn name(session: &ReviewSession, path: &Path) -> String {
    path.strip_prefix(&session.root)
        .unwrap_or(path)
        .display()
        .to_string()
}

/// Refuses to apply `session` because of `files` (each a name and what is
/// wrong with it), with the way out when other files are accepted too.
pub(super) fn refusal(session: &ReviewSession, files: &[String]) -> ResponseError {
    let accepted = session.files.iter().filter(|f| f.hunk_counts().0 > 0);
    let rest = match (accepted.count() > files.len(), files.len()) {
        (false, _) => "",
        (true, 1) => "; reject it to apply the rest",
        (true, _) => "; reject them to apply the rest",
    };
    stale(files.join(", ") + rest)
}

/// Applies `plan` to the buffer of `file`, unless [`save_accepted`] already
/// did.
pub(super) fn execute_apply(
    plan: &FileApplyPlan,
    file: &ReviewFile,
    editor: &mut EditorState,
) -> Result<ReviewAppliedFile, ResponseError> {
    let version = match plan.buffer {
        Some(bid) if plan.accepted_hunks > 0 => {
            let buf = editor
                .buffer(bid)
                .ok_or_else(|| stale(format!("buffer {} closed", bid.0)))?;
            let changes = build_single_changeset(buf, &plan.final_text)?;
            Some(commit(editor, bid, changes, TxOrigin::External, None)?)
        }
        open => open.and_then(|id| editor.buffer(id)).map(|b| b.version().0),
    };
    Ok(ReviewAppliedFile {
        path: Some(plan.path.display().to_string()),
        buffer: plan.buffer.map(|b| BufferRef(b.0)),
        version,
        deleted: file.deletion.is_some_and(|deletion| deletion.done),
        accepted_hunks: plan.accepted_hunks,
        rejected_hunks: plan.rejected_hunks,
        rejection_reasons: plan.reasons.clone(),
        text: None,
    })
}

fn build_single_changeset(buf: &Buffer, final_text: &str) -> Result<ChangeSet, ResponseError> {
    let cur = buf.rope().to_string();
    if cur == final_text {
        return Ok(ChangeSet::empty());
    }
    let (cb, fb) = (cur.as_bytes(), final_text.as_bytes());
    let mut pre = cb.iter().zip(fb).take_while(|(a, b)| a == b).count();
    while pre > 0 && (!cur.is_char_boundary(pre) || !final_text.is_char_boundary(pre)) {
        pre -= 1;
    }
    let suf = cb[pre..]
        .iter()
        .rev()
        .zip(fb[pre..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let mut old_end = cur.len().saturating_sub(suf).max(pre);
    let mut new_end = final_text.len().saturating_sub(suf).max(pre);
    while old_end < cur.len() && !cur.is_char_boundary(old_end) {
        old_end += 1;
    }
    while new_end < final_text.len() && !final_text.is_char_boundary(new_end) {
        new_end += 1;
    }
    let edit = Edit::new(ByteIdx(pre), ByteIdx(old_end), &final_text[pre..new_end]);
    ChangeSet::single(edit, buf.rope()).map_err(req_failed)
}

/// The reasons of the rejected hunks of `file` that have one, in file
/// order, with 1-based base lines.
pub(crate) fn rejection_reasons(file: &ReviewFile) -> Vec<RejectionReason> {
    file.hunks
        .iter()
        .filter(|h| h.decision == HunkDecision::Rejected)
        .filter_map(|h| {
            let range = (h.diff.old_start, h.diff.old_count);
            file.reasons.get(&range).map(|reason| RejectionReason {
                base_line: range.0 + 1,
                base_lines: range.1,
                reason: reason.clone(),
            })
        })
        .collect()
}
