//! Applying a finished review: every file's accepted hunks, checked against
//! the version the review was proposed for, as one undoable change per file
//! (or an atomic save for a file no buffer holds).

use std::fs;
use std::path::PathBuf;

use ruvi_core::buffer::Buffer;
use ruvi_core::coords::ByteIdx;
use ruvi_core::editor::{BufferId, EditorState};
use ruvi_core::io;
use ruvi_core::review::{HunkDecision, ReviewFile, ReviewSession};
use ruvi_core::tx::{ChangeSet, Edit, TxOrigin};
use ruvi_protocols::jsonrpc::ResponseError;
use ruvi_protocols::plugin::{BufferRef, RejectionReason, ReviewAppliedFile};

use super::super::editor::commit;
use super::{check_version, find_open_buffer_by_path, req_failed, stale};

pub(super) struct FileApplyPlan {
    path: PathBuf,
    buffer: Option<BufferId>,
    final_text: String,
    accepted_hunks: usize,
    rejected_hunks: usize,
    reasons: Vec<RejectionReason>,
}

pub(super) fn plan_apply(
    session: &ReviewSession,
    editor: &EditorState,
) -> Result<Vec<FileApplyPlan>, ResponseError> {
    let mut plans = Vec::with_capacity(session.files.len());
    for (idx, file) in session.files.iter().enumerate() {
        let (accepted_hunks, rej, pend) = file.hunk_counts();
        let mut target = file.buffer;
        if accepted_hunks > 0 {
            if let Some(bid) = target {
                let buf = editor
                    .buffer(bid)
                    .ok_or_else(|| stale(format!("buffer {} closed during review", bid.0)))?;
                check_version(bid, buf, file.base_version)?;
            } else if let Some(bid) = find_open_buffer_by_path(editor, &file.path) {
                let buf = editor.buffer(bid).expect("open buffer");
                let mut before = file.clone();
                before.hunks.clear();
                if *buf.rope() != before.reconstruct_final_text() {
                    return Err(stale(format!(
                        "{} was modified during review",
                        file.path.display()
                    )));
                }
                target = Some(bid);
            }
        }
        plans.push(FileApplyPlan {
            path: file.path.clone(),
            buffer: target,
            final_text: session.reconstruct_final_text(idx).unwrap_or_default(),
            accepted_hunks,
            rejected_hunks: rej + pend,
            reasons: rejection_reasons(file),
        });
    }
    Ok(plans)
}

pub(super) fn execute_apply(
    plan: &FileApplyPlan,
    editor: &mut EditorState,
) -> Result<ReviewAppliedFile, ResponseError> {
    let (buffer, version) = if plan.accepted_hunks == 0 {
        let ver = plan
            .buffer
            .and_then(|id| editor.buffer(id))
            .map(|b| b.version().0);
        (plan.buffer, ver)
    } else {
        let (bid, save_disk) = if let Some(bid) = plan.buffer {
            (bid, false)
        } else {
            if let Some(p) = plan.path.parent().filter(|p| !p.as_os_str().is_empty()) {
                fs::create_dir_all(p).map_err(req_failed)?;
            }
            (
                editor.open_file_hidden(&plan.path).map_err(req_failed)?,
                true,
            )
        };
        let changes = {
            let buf = editor
                .buffer(bid)
                .ok_or_else(|| stale(format!("buffer {} closed", bid.0)))?;
            build_single_changeset(buf, &plan.final_text)?
        };
        let ver = commit(editor, bid, changes, TxOrigin::External, None)?;
        if save_disk && let Some(buf) = editor.buffer_mut(bid) {
            io::save_file(buf, Some(&plan.path), false).map_err(req_failed)?;
        }
        (Some(bid), Some(ver))
    };
    Ok(ReviewAppliedFile {
        path: Some(plan.path.display().to_string()),
        buffer: buffer.map(|b| BufferRef(b.0)),
        version,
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
