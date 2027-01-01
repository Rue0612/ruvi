//! External plugin host wiring for `review/propose`, `review/focus`, and
//! `review/resolved`. Each open review lives in a tab of its own
//! ([`super::review_view`]).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use ruvi_core::buffer::Buffer;
use ruvi_core::coords::ByteIdx;
use ruvi_core::disk_base::DiskBase;
use ruvi_core::editor::{BufferId, EditorState};
use ruvi_core::git_internals::is_git_internal;
use ruvi_core::io;
use ruvi_core::pull_request::Tickets;
use ruvi_core::review::{
    ReviewDecision as CoreDecision, ReviewFile, ReviewLayout as CoreLayout, ReviewSession,
    ReviewStore,
};
use ruvi_core::sandbox::Led;
use ruvi_core::tx::{ChangeSet, Edit, Transaction, TxOrigin};
use ruvi_protocols::jsonrpc::{ResponseError, error_codes};
use ruvi_protocols::plugin::{
    BufferRef, PERMISSION_DENIED, ReviewAppliedFile, ReviewDecision, ReviewFileChange,
    ReviewFocusParams, ReviewId, ReviewLayout, ReviewProposeParams, ReviewProposeResult,
    ReviewPullRequestPlan, ReviewResolvedParams, STALE_VERSION, TextEdit,
};

use super::editor::{MAX_EDITS_PER_CALL, byte_at};
use super::invalid;
use super::pull_read::PullReadings;
use super::review_direct::DirectWay;
use super::review_list::{ListKeys, check_files, close_unseen, list_name};
use super::review_pull::check_bases;
use super::review_text::PullText;
use super::review_view::ReviewView;
use super::roots::{Root, lead};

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
    /// The code of finished reviews that is in open files.
    accepted: Vec<AcceptedFile>,
    trash: Trash,
    /// Files moved to the trash, until the event loop takes them.
    trashed: Vec<PathBuf>,
    /// Buffers whose file a review wrote, until the event loop takes them.
    saved: Vec<BufferId>,
    /// `review_pull_request` in `config.toml`.
    pub(super) pull_requests: bool,
    /// What may go to one before it is read.
    pub(super) direct: DirectWay,
    pub(super) tickets: Tickets,
    pub(super) openers: super::review_opener::Openers,
    pub(super) destinations: super::review_destination::DestinationProbes,
    /// What the plugins said of the pull requests, by review id.
    pub(super) plans: BTreeMap<u64, ReviewPullRequestPlan>,
    /// What each review on its way to GitHub will be.
    pub(super) sending: BTreeMap<u64, ResolvedReview>,
    /// What the user wrote for the pull requests, by review id.
    pub(super) texts: BTreeMap<u64, PullText>,
    /// The pull requests that are read here.
    pub(super) readings: PullReadings,
    /// The keys shown under a list of texts, and the keymaps' revision.
    pub(super) list_keys: Option<(u64, ListKeys)>,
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
        allowed_roots: &[Root],
    ) -> Result<ReviewProposeResult, ResponseError> {
        if params.changes.is_empty() {
            return Err(invalid("review/propose requires at least one file change"));
        }
        let earlier = self.earlier(plugin, allowed_roots, params.pull_request.as_ref())?;
        let list = list_name(params)?;
        let files = params
            .changes
            .iter()
            .enumerate()
            .map(|(i, c)| prepare_review_file(i, c, &*editor, allowed_roots))
            .collect::<Result<Vec<_>, _>>()?;
        if list.is_some() {
            check_files(&files, editor)?;
        }
        check_bases(&files, earlier.as_ref())?;
        let title = params
            .title
            .as_deref()
            .filter(|t| !t.trim().is_empty())
            .unwrap_or(DEFAULT_REVIEW_TITLE);
        let id = self.store.insert(ReviewSession {
            plugin: plugin.to_owned(),
            title: title.to_owned(),
            description: params.description.clone(),
            root: allowed_roots
                .first()
                .map(|root| root.real().to_path_buf())
                .unwrap_or_default(),
            layout: from_proto_layout(params.layout),
            files,
            list,
            ..ReviewSession::default()
        });
        self.plan(id, params.pull_request.as_ref());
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
    /// Why review `id` can't be applied now, if so.
    pub(crate) fn blocked(&mut self, id: u64, editor: &EditorState) -> Option<ResponseError> {
        plan_apply(self.store.get_mut(id)?, editor).err()
    }
    /// Finishes session `id`: checks that no file changed since it was
    /// proposed, then applies the accepted hunks as one undoable
    /// [`Transaction`] per file and saves each file, open or not (decision
    /// 0063). When a file can't be saved, the review stays open.
    pub(crate) fn finish(
        &mut self,
        id: u64,
        editor: &mut EditorState,
    ) -> Result<ResolvedReview, ResponseError> {
        let _ = self.sync(editor);
        let session = self
            .store
            .get_mut(id)
            .ok_or_else(|| invalid(format!("no review {id}")))?;
        let open: Vec<BufferId> = editor.buffer_ids().collect();
        let mut plans = plan_apply(session, editor)?;
        save_accepted(&mut plans, session, editor, &mut self.saved)?;
        // Last, so that code that moved is in its new file first.
        trash_accepted(session, self.trash, editor, &mut self.trashed)?;
        let session = self.store.remove(id).expect("session just validated");
        self.close_view(editor, id);
        let decision = decision_of(&session);
        let mut applied = plans
            .iter()
            .zip(&session.files)
            .map(|(p, file)| execute_apply(p, file, editor))
            .collect::<Result<Vec<_>, _>>()?;
        if session.list.is_some() {
            close_unseen(&mut applied, &mut self.saved, &open, editor);
        }
        self.follow_accepted(&session.plugin, id, &applied, editor);
        Ok(ResolvedReview {
            plugin: session.plugin,
            params: ReviewResolvedParams {
                review: ReviewId(session.id),
                decision,
                applied,
                pull_request: None,
            },
        })
    }
    /// Cancels session `id` with zero buffer mutation and returns `Rejected`.
    pub(crate) fn cancel(&mut self, id: u64, editor: &mut EditorState) -> Option<ResolvedReview> {
        if self.close_reading(id) {
            return None;
        }
        let session = self.store.remove(id)?;
        self.close_view(editor, id);
        let applied = session
            .files
            .iter()
            .map(|f| ReviewAppliedFile {
                path: Some(f.path.display().to_string()),
                buffer: f.buffer.map(|b| BufferRef(b.0)),
                version: f.base_version,
                deleted: f.deletion.is_some_and(|deletion| deletion.done),
                accepted_hunks: 0,
                rejected_hunks: f.hunks.len(),
                rejection_reasons: Vec::new(),
                text: None,
            })
            .collect();
        Some(ResolvedReview {
            plugin: session.plugin,
            params: ReviewResolvedParams {
                review: ReviewId(session.id),
                decision: ReviewDecision::Rejected,
                applied,
                pull_request: None,
            },
        })
    }
    /// Drops every review owned by `plugin` (on plugin stop or crash).
    pub(crate) fn drop_plugin(&mut self, plugin: &str, editor: &mut EditorState) -> usize {
        self.accepted.retain(|file| file.plugin != plugin);
        let gone = self.store.remove_plugin(plugin);
        for session in &gone {
            self.close_view(editor, session.id);
        }
        self.forget_ended();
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
    /// The buffers whose file reviews wrote since the last call.
    pub(crate) fn take_saved(&mut self) -> Vec<BufferId> {
        std::mem::take(&mut self.saved)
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

fn prepare_review_file(
    idx: usize,
    change: &ReviewFileChange,
    editor: &EditorState,
    allowed_roots: &[Root],
) -> Result<ReviewFile, ResponseError> {
    if let Some(base) = &change.base {
        return base::prepare(idx, change, base, allowed_roots);
    }
    if change.delete {
        return delete::prepare(idx, change, editor, allowed_roots);
    }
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
    // The buffer is what changes, whatever path came with it.
    if let Some((path, led)) = open_id.and_then(|id| {
        let buf = editor.buffer(id)?;
        buf.path().zip(buf.led())
    }) {
        refuse_git(&path.display().to_string(), &led)?;
    }
    if let Some(bid) = open_id {
        check_version(bid, editor.buffer(bid).expect("validated"), change.version)?;
    }
    // A buffer nobody has seen is no reason to leave the file unsaved (such
    // as the one a finished review saved through): review the file itself.
    let unseen = open_id.filter(|&id| editor.is_untouched(id));
    // The file the end of the review writes, when it may.
    let own = open_id.and_then(|id| own_file(editor, id, allowed_roots));
    let open_id = open_id.filter(|_| unseen.is_none() || own.is_none());
    let writes = open_id.is_none() || own.is_some();
    let checked = own.or(checked);
    let (path, buffer, before_buf, disk) = if let Some(bid) = open_id {
        let buf = editor.buffer(bid).expect("validated buffer");
        let path = checked
            .or_else(|| buf.path().cloned())
            .unwrap_or_else(|| PathBuf::from(format!("[buffer {}]", bid.0)));
        let open = Some((bid, buf.version().0));
        let before = Buffer::from_rope(buf.rope().clone());
        (path, open, before, DiskBase::of(buf))
    } else {
        let resolved = checked.expect("validated path");
        let on_disk = io::load_real_file(&resolved).map_err(|err| req_failed(err.for_plugin()))?;
        // The edits of a change by buffer count in that buffer's text.
        let asked = unseen.filter(|_| change.buffer.is_some());
        if asked.is_some_and(|id| editor.buffer(id).map(Buffer::rope) != Some(on_disk.rope())) {
            return Err(stale(format!("change {idx}: the file changed on disk")));
        }
        let disk = DiskBase::of(&on_disk);
        (resolved, None, on_disk, disk)
    };
    let before = before_buf.rope().to_string();
    let after = apply_edits_in_memory(idx, &before_buf, &change.edits)?;
    let (buffer, version) = buffer.unzip();
    let mut file = ReviewFile::from_texts(path, buffer, version, &before, &after);
    file.disk = writes.then_some(disk);
    Ok(file)
}

/// The file `:w` writes for buffer `id`, without links, when it is in
/// `roots` and none of Git's own.
fn own_file(editor: &EditorState, id: BufferId, roots: &[Root]) -> Option<PathBuf> {
    if editor.is_scratch(id) || editor.is_draft(id) {
        return None;
    }
    let path = std::path::absolute(editor.buffer(id)?.path()?).ok()?;
    resolve_checked_path(path.to_str()?, roots).ok()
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

fn resolve_checked_path(raw: &str, allowed_roots: &[Root]) -> Result<PathBuf, ResponseError> {
    if raw.is_empty() || raw.contains('\0') {
        return Err(invalid("path must be non-empty and contain no NUL bytes"));
    }
    let first = allowed_roots
        .first()
        .ok_or_else(|| ResponseError::new(PERMISSION_DENIED, "no allowed workspace root"))?;
    let p = Path::new(raw);
    let led = lead(&first.real().join(p), allowed_roots)
        .filter(|led| allowed_roots.iter().any(|root| root.holds(&led.real)))
        .ok_or_else(|| {
            let msg = format!("path `{raw}` is outside the allowed workspace roots");
            ResponseError::new(PERMISSION_DENIED, msg)
        })?;
    refuse_git(raw, &led)?;
    Ok(led.real)
}

/// Refuses Git's own files, whose settings and hooks name programs that Git
/// runs (decision 0040). A link that leads nowhere would create a file elsewhere.
fn refuse_git(name: &str, led: &Led) -> Result<(), ResponseError> {
    let why = if led.nowhere {
        "is behind a link that leads nowhere"
    } else if is_git_internal(&led.real) {
        "belongs to Git"
    } else {
        return Ok(());
    };
    let msg = format!("`{name}` {why}: a review can't change it");
    Err(ResponseError::new(PERMISSION_DENIED, msg))
}

fn find_open_buffer_by_path(editor: &EditorState, target: &Path) -> Option<BufferId> {
    editor.buffer_ids().find(|&id| {
        editor
            .buffer(id)
            .is_some_and(|buf| is_buffer_of(buf, target))
    })
}

/// Whether `buf` holds the file at `target`, by this or another name.
pub(super) fn is_buffer_of(buf: &Buffer, target: &Path) -> bool {
    buf.is_same_file(target) || buf.path().is_some_and(|path| path == target)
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

/// The decision on the whole of `session`, as `review/resolved` says it.
pub(super) fn decision_of(session: &ReviewSession) -> ReviewDecision {
    match session.summary_decision() {
        CoreDecision::Accepted => ReviewDecision::Accepted,
        CoreDecision::Partial => ReviewDecision::Partial,
        CoreDecision::Rejected => ReviewDecision::Rejected,
    }
}

fn stale(msg: impl Into<String>) -> ResponseError {
    ResponseError::new(STALE_VERSION, msg)
}
pub(super) fn req_failed(err: impl std::fmt::Display) -> ResponseError {
    ResponseError::new(error_codes::REQUEST_FAILED, err.to_string())
}

#[path = "review_undone.rs"]
mod undone;
#[path = "review_update.rs"]
mod update;
use undone::AcceptedFile;
#[path = "review_apply.rs"]
mod apply;
use apply::{execute_apply, plan_apply, save_accepted};
pub(super) use apply::{rejection_reasons, unsaved_files};
#[path = "review_base.rs"]
mod base;
#[path = "review_delete.rs"]
mod delete;
pub(super) use delete::going_files;
use delete::{Trash, trash_accepted};
#[cfg(test)]
#[path = "review_disk_tests.rs"]
mod disk_tests;
#[cfg(test)]
#[path = "review_git_tests.rs"]
mod git_tests;
#[cfg(test)]
#[path = "review_open_tests.rs"]
mod open_tests;
#[cfg(test)]
#[path = "review_tests.rs"]
mod tests;
