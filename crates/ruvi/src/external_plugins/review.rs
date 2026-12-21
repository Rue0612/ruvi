//! External plugin host wiring for `review/propose`, `review/focus`, and
//! `review/resolved`. Each open review lives in a tab of its own
//! ([`super::review_view`]).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Component, Path, PathBuf};

use ruvi_core::buffer::Buffer;
use ruvi_core::coords::ByteIdx;
use ruvi_core::editor::{BufferId, EditorState};
use ruvi_core::io;
use ruvi_core::review::{
    ReviewDecision as CoreDecision, ReviewFile, ReviewLayout as CoreLayout, ReviewSession,
    ReviewStore,
};
use ruvi_core::tx::{ChangeSet, Edit, Transaction, TxOrigin};
use ruvi_protocols::jsonrpc::{ResponseError, error_codes};
use ruvi_protocols::plugin::{
    BufferRef, PERMISSION_DENIED, ReviewAppliedFile, ReviewDecision, ReviewFileChange,
    ReviewFocusParams, ReviewId, ReviewLayout, ReviewProposeParams, ReviewProposeResult,
    ReviewResolvedParams, STALE_VERSION, TextEdit,
};

use super::editor::{MAX_EDITS_PER_CALL, byte_at, commit};
use super::review_view::ReviewView;

/// Default title when a plugin omits `title` in `review/propose`.
const DEFAULT_REVIEW_TITLE: &str = "Review";

/// Notification payload ready to send back to the owning plugin (`review/resolved`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ResolvedReview {
    pub(crate) plugin: String,
    pub(crate) params: ReviewResolvedParams,
}

/// Host-side registry of active plugin review sessions.
#[derive(Clone, Debug, Default)]
pub(crate) struct PluginReviews {
    pub(super) store: ReviewStore,
    /// The tab of each open review, by review id.
    pub(super) views: BTreeMap<u64, ReviewView>,
}

impl PluginReviews {
    /// Serves `review/propose`: validates edits and path boundaries, computes
    /// proposed texts strictly in memory, and opens a new [`ReviewSession`]
    /// in a tab of its own.
    pub(crate) fn propose(
        &mut self,
        plugin: &str,
        params: &ReviewProposeParams,
        editor: &mut EditorState,
        allowed_roots: &[PathBuf],
    ) -> Result<ReviewProposeResult, ResponseError> {
        if params.changes.is_empty() {
            return Err(invalid("review/propose requires at least one file change"));
        }
        let files = params
            .changes
            .iter()
            .enumerate()
            .map(|(i, c)| prepare_review_file(i, c, &*editor, allowed_roots))
            .collect::<Result<Vec<_>, _>>()?;
        let title = params
            .title
            .as_deref()
            .filter(|t| !t.trim().is_empty())
            .unwrap_or(DEFAULT_REVIEW_TITLE);
        let id = self.store.insert(ReviewSession {
            plugin: plugin.to_owned(),
            title: title.to_owned(),
            description: params.description.clone(),
            layout: from_proto_layout(params.layout),
            files,
            ..ReviewSession::default()
        });
        self.open_view(editor, id);
        Ok(ReviewProposeResult {
            review: ReviewId(id),
        })
    }
    /// Serves `review/focus`: focuses a review owned by `plugin` and shows
    /// its tab.
    pub(crate) fn focus(
        &mut self,
        plugin: &str,
        params: &ReviewFocusParams,
        editor: &mut EditorState,
    ) -> Result<(), ResponseError> {
        let id = params.review.0;
        let session = self
            .store
            .get_mut(id)
            .filter(|s| s.plugin == plugin)
            .ok_or_else(|| invalid(format!("no review {id} owned by plugin `{plugin}`")))?;
        let note = params
            .note
            .as_ref()
            .map(|s| (!s.is_empty()).then(|| s.clone()));
        let layout = params.layout.map(from_proto_layout);
        session
            .focus(params.file.as_deref(), params.hunk, layout, note)
            .map_err(|e| invalid(e.to_string()))?;
        let (file, hunk) = (session.active_file, session.active_hunk);
        self.store.set_active(id);
        self.show(editor, id, file, Some(hunk));
        Ok(())
    }
    /// Finishes session `id`: checks `STALE_VERSION`, applies accepted hunks as
    /// one atomic undoable [`Transaction`] per file (or atomic save for unopened
    /// files), removes the session, and returns `review/resolved`.
    pub(crate) fn finish(
        &mut self,
        id: u64,
        editor: &mut EditorState,
    ) -> Result<ResolvedReview, ResponseError> {
        let _ = self.sync(editor);
        let plans = plan_apply(
            self.store
                .get_mut(id)
                .ok_or_else(|| invalid(format!("no review {id}")))?,
            editor,
        )?;
        let session = self.store.remove(id).expect("session just validated");
        self.close_view(editor, id);
        let decision = match session.summary_decision() {
            CoreDecision::Accepted => ReviewDecision::Accepted,
            CoreDecision::Partial => ReviewDecision::Partial,
            CoreDecision::Rejected => ReviewDecision::Rejected,
        };
        let applied = plans
            .iter()
            .map(|p| execute_apply(p, editor))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(ResolvedReview {
            plugin: session.plugin,
            params: ReviewResolvedParams {
                review: ReviewId(session.id),
                decision,
                applied,
            },
        })
    }
    /// Cancels session `id` with zero buffer mutation and returns `Rejected`.
    pub(crate) fn cancel(&mut self, id: u64, editor: &mut EditorState) -> Option<ResolvedReview> {
        let session = self.store.remove(id)?;
        self.close_view(editor, id);
        let applied = session
            .files
            .iter()
            .map(|f| ReviewAppliedFile {
                path: Some(f.path.display().to_string()),
                buffer: f.buffer.map(|b| BufferRef(b.0)),
                version: f.base_version,
                accepted_hunks: 0,
                rejected_hunks: f.hunks.len(),
            })
            .collect();
        Some(ResolvedReview {
            plugin: session.plugin,
            params: ReviewResolvedParams {
                review: ReviewId(session.id),
                decision: ReviewDecision::Rejected,
                applied,
            },
        })
    }
    /// Drops every review owned by `plugin` (on plugin stop or crash).
    pub(crate) fn drop_plugin(&mut self, plugin: &str, editor: &mut EditorState) -> usize {
        let gone = self.store.remove_plugin(plugin);
        for session in &gone {
            self.close_view(editor, session.id);
        }
        gone.len()
    }
    #[cfg(test)]
    /// Drops reviews whose owning plugin no longer satisfies `keep`.
    pub(crate) fn retain_plugins(&mut self, mut keep: impl FnMut(&str) -> bool) -> bool {
        let gone: Vec<_> = self
            .store
            .sessions()
            .iter()
            .filter(|s| !keep(&s.plugin))
            .map(|s| s.plugin.clone())
            .collect();
        for p in &gone {
            self.store.remove_plugin(p);
        }
        !gone.is_empty()
    }
    #[must_use]
    pub(crate) fn store(&self) -> &ReviewStore {
        &self.store
    }
    #[cfg(test)]
    pub(crate) fn active_snapshot(&self) -> Option<ruvi_core::review::ReviewSnapshot> {
        self.store.active().map(ReviewSession::snapshot)
    }
    #[cfg(test)]
    pub(crate) fn store_mut(&mut self) -> &mut ReviewStore {
        &mut self.store
    }
}

struct FileApplyPlan {
    path: PathBuf,
    buffer: Option<BufferId>,
    final_text: String,
    accepted_hunks: usize,
    rejected_hunks: usize,
}

fn plan_apply(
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
        });
    }
    Ok(plans)
}

fn execute_apply(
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
    })
}

fn prepare_review_file(
    idx: usize,
    change: &ReviewFileChange,
    editor: &EditorState,
    allowed_roots: &[PathBuf],
) -> Result<ReviewFile, ResponseError> {
    if change.path.is_none() && change.buffer.is_none() {
        return Err(invalid(format!(
            "change {idx}: requires `path` or `buffer`"
        )));
    }
    if change.edits.len() > MAX_EDITS_PER_CALL {
        return Err(invalid(format!(
            "change {idx}: at most {MAX_EDITS_PER_CALL} edits"
        )));
    }
    let checked = change
        .path
        .as_deref()
        .map(|r| resolve_checked_path(r, allowed_roots))
        .transpose()?;
    let open_id = match change.buffer {
        Some(bref) => {
            let bid = BufferId(bref.0);
            editor
                .buffer(bid)
                .ok_or_else(|| invalid(format!("change {idx}: no buffer {}", bref.0)))?;
            Some(bid)
        }
        None => find_open_buffer_by_path(editor, checked.as_deref().expect("checked")),
    };
    let (path, buffer, base_version, before_buf) = if let Some(bid) = open_id {
        let buf = editor.buffer(bid).expect("validated buffer");
        check_version(bid, buf, change.version)?;
        let path = checked
            .or_else(|| buf.path().cloned())
            .unwrap_or_else(|| PathBuf::from(format!("[buffer {}]", bid.0)));
        (
            path,
            Some(bid),
            Some(buf.version().0),
            Buffer::from_rope(buf.rope().clone()),
        )
    } else {
        let resolved = checked.expect("validated path");
        (
            resolved.clone(),
            None,
            None,
            io::load_file(&resolved).map_err(req_failed)?,
        )
    };
    let before = before_buf.rope().to_string();
    let after = apply_edits_in_memory(idx, &before_buf, &change.edits)?;
    Ok(ReviewFile::from_texts(
        path,
        buffer,
        base_version,
        &before,
        &after,
    ))
}

fn apply_edits_in_memory(
    idx: usize,
    base: &Buffer,
    raw_edits: &[TextEdit],
) -> Result<String, ResponseError> {
    let mut edits = Vec::with_capacity(raw_edits.len());
    for (i, e) in raw_edits.iter().enumerate() {
        let at = |p| byte_at(base, p).map_err(|w| invalid(format!("change {idx} edit {i}: {w}")));
        let (start, end) = (at(e.start)?, at(e.end)?);
        if end < start {
            return Err(invalid(format!("change {idx} edit {i}: end before start")));
        }
        edits.push(Edit::new(ByteIdx(start), ByteIdx(end), e.text.clone()));
    }
    edits.sort_by_key(|e| (e.start, e.old_end));
    let cs = ChangeSet::from_edits(edits, base.rope())
        .map_err(|e| invalid(format!("change {idx}: {e}")))?;
    let mut rope = base.rope().clone();
    Transaction::new(cs, None, None, None, TxOrigin::External)
        .apply(&mut rope)
        .map_err(|e| invalid(format!("change {idx}: {e}")))?;
    Ok(rope.to_string())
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

fn resolve_checked_path(raw: &str, allowed_roots: &[PathBuf]) -> Result<PathBuf, ResponseError> {
    if raw.is_empty() || raw.contains('\0') {
        return Err(invalid("path must be non-empty and contain no NUL bytes"));
    }
    let first = allowed_roots
        .first()
        .ok_or_else(|| ResponseError::new(PERMISSION_DENIED, "no allowed workspace root"))?;
    let p = Path::new(raw);
    let resolved = resolve_path(&if p.is_absolute() {
        p.to_path_buf()
    } else {
        first.join(p)
    });
    let ok = allowed_roots
        .iter()
        .any(|r| resolved.starts_with(fs::canonicalize(r).unwrap_or_else(|_| resolve_path(r))));
    if !ok {
        let msg = format!("path `{raw}` is outside the allowed workspace roots");
        return Err(ResponseError::new(PERMISSION_DENIED, msg));
    }
    Ok(resolved)
}

fn resolve_path(path: &Path) -> PathBuf {
    let mut cur = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::Prefix(_) | Component::RootDir => cur.push(comp.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                cur.pop();
            }
            Component::Normal(seg) => {
                cur.push(seg);
                if let Ok(canon) = fs::canonicalize(&cur) {
                    cur = canon;
                }
            }
        }
    }
    cur
}

fn find_open_buffer_by_path(editor: &EditorState, target: &Path) -> Option<BufferId> {
    let tid = io::file_identity(target).ok();
    editor.buffer_ids().find(|&id| {
        editor.buffer(id).is_some_and(|buf| {
            let same_id = tid.is_some() && buf.file_identity() == tid;
            same_id
                || buf.path().is_some_and(|p| {
                    p == target || fs::canonicalize(p).ok().as_deref() == Some(target)
                })
        })
    })
}

fn check_version(id: BufferId, buf: &Buffer, expected: Option<u64>) -> Result<(), ResponseError> {
    let ver = buf.version().0;
    if let Some(exp) = expected
        && ver != exp
    {
        return Err(stale(format!(
            "buffer {} is at version {ver}, not {exp}",
            id.0
        )));
    }
    Ok(())
}

const fn from_proto_layout(layout: ReviewLayout) -> CoreLayout {
    match layout {
        ReviewLayout::SideBySide => CoreLayout::SideBySide,
        ReviewLayout::Inline => CoreLayout::Inline,
    }
}

fn invalid(msg: impl Into<String>) -> ResponseError {
    ResponseError::new(error_codes::INVALID_PARAMS, msg)
}
fn stale(msg: impl Into<String>) -> ResponseError {
    ResponseError::new(STALE_VERSION, msg)
}
fn req_failed(err: impl std::fmt::Display) -> ResponseError {
    ResponseError::new(error_codes::REQUEST_FAILED, err.to_string())
}

#[cfg(test)]
#[path = "review_tests.rs"]
mod tests;
