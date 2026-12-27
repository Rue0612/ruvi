//! Applying a finished review: every file's accepted hunks, checked against
//! what the review was proposed for, as one undoable change per file, saved
//! when no buffer held the file (decision 0039).

use std::path::{Path, PathBuf};

use ruvi_core::buffer::Buffer;
use ruvi_core::coords::ByteIdx;
use ruvi_core::disk_base::{DiskBase, DiskBaseError};
use ruvi_core::editor::{BufferId, EditorState};
use ruvi_core::review::{HunkDecision, ReviewFile, ReviewSession};
use ruvi_core::tx::{ChangeSet, Edit, TxOrigin};
use ruvi_protocols::jsonrpc::ResponseError;
use ruvi_protocols::plugin::{BufferRef, RejectionReason, ReviewAppliedFile};

use super::super::editor::commit;
use super::{check_version, delete, find_open_buffer_by_path, req_failed, stale};

pub(super) struct FileApplyPlan {
    path: PathBuf,
    buffer: Option<BufferId>,
    /// What the file must still hold on disk, when it has accepted hunks
    /// and no buffer.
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
    let mut plans = Vec::with_capacity(session.files.len());
    let mut changed = Vec::new();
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
            let why = delete::blocked(session, index, editor);
            changed.extend(why.map(|why| format!("{} {why}", name(session, &file.path))));
        } else if accepted_hunks > 0 {
            if let Some(bid) = file.buffer {
                let buf = editor
                    .buffer(bid)
                    .ok_or_else(|| stale(format!("buffer {} closed during review", bid.0)))?;
                check_version(bid, buf, file.base_version)?;
            } else if let Some(bid) = find_open_buffer_by_path(editor, &file.path)
                .filter(|&id| !editor.is_untouched(id) || saved(editor, id, &plan))
            {
                let buf = editor.buffer(bid).expect("open buffer");
                // The final text is there when an earlier try saved it.
                if *buf.rope() != file.before_text() && *buf.rope() != plan.final_text {
                    return Err(stale(format!(
                        "{} was modified during review",
                        name(session, &file.path)
                    )));
                }
                plan.buffer = Some(bid);
            } else {
                let base = file.disk.as_ref().ok_or_else(|| {
                    stale(format!("{} was never read", name(session, &file.path)))
                })?;
                if let Err(why) = base.check(&file.path) {
                    changed.push(format!("{} {why}", name(session, &file.path)));
                }
                plan.disk = Some(base.clone());
            }
        }
        plans.push(plan);
    }
    if changed.is_empty() {
        return Ok(plans);
    }
    Err(refusal(session, &changed))
}

/// Whether an earlier try of this finish wrote `plan` through buffer `id`.
fn saved(editor: &EditorState, id: BufferId, plan: &FileApplyPlan) -> bool {
    editor.buffer(id).is_some_and(|buf| {
        *buf.rope() == plan.final_text && DiskBase::of(buf).check(&plan.path).is_ok()
    })
}

/// Saves the accepted hunks of every file no buffer holds; `plans` then
/// name the hidden buffer of each.
///
/// # Errors
/// `STALE_VERSION` at the first file that can't be saved. The ones before
/// it stay saved, and planning again takes them as done.
pub(super) fn save_unopened(
    plans: &mut [FileApplyPlan],
    session: &ReviewSession,
    editor: &mut EditorState,
) -> Result<(), ResponseError> {
    let mut saved = Vec::new();
    for plan in plans {
        let Some(base) = plan.disk.take() else {
            continue;
        };
        let file = name(session, &plan.path);
        match save_one(plan, &base, editor) {
            Ok(id) => plan.buffer = Some(id),
            Err(why) => {
                let mut err = refusal(session, &[format!("{file} {why}")]);
                if !saved.is_empty() {
                    err.message.push_str("; already applied: ");
                    err.message.push_str(&saved.join(", "));
                }
                return Err(err);
            }
        }
        saved.push(file);
    }
    Ok(())
}

/// Saves `plan` over `base`, as one undoable change of a hidden buffer.
fn save_one(
    plan: &FileApplyPlan,
    base: &DiskBase,
    editor: &mut EditorState,
) -> Result<BufferId, String> {
    let text = |err: DiskBaseError| err.to_string();
    base.check(&plan.path).map_err(text)?;
    let open: Vec<BufferId> = editor.buffer_ids().collect();
    let id = match find_open_buffer_by_path(editor, &plan.path) {
        // Unseen, and maybe older than the file it is about to write.
        Some(id) => {
            editor
                .reload_buffer_from_disk(id)
                .map_err(|err| text(err.into()))?;
            id
        }
        None => editor
            .open_file_hidden(&plan.path)
            .map_err(|err| text(err.into()))?,
    };
    let changed = editor
        .buffer(id)
        .ok_or_else(|| stale("the buffer closed"))
        .and_then(|buf| build_single_changeset(buf, &plan.final_text))
        .and_then(|changes| commit(editor, id, changes, TxOrigin::External, None));
    let saved = match (changed, editor.buffer_mut(id)) {
        (Ok(_), Some(buf)) => base.save(buf, &plan.path).map_err(text),
        (Err(err), _) => Err(err.message),
        (Ok(_), None) => Err("closed".to_owned()),
    };
    if saved.is_err() && !open.contains(&id) {
        let _ = editor.delete_buffer(id, true);
    }
    saved.map(|()| id)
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

/// Applies `plan` to the buffer of `file`, unless [`save_unopened`] already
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
fn rejection_reasons(file: &ReviewFile) -> Vec<RejectionReason> {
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
