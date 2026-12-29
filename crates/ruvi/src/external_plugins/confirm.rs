//! Validation, anti-spoofing, and FIFO queueing for external plugin
//! `ui/confirm` dialogs on top of Ruvi's reusable [`DialogSnapshot`]
//! (`docs/decisions/0010-reusable-ui-components.md`).

use std::collections::{BTreeSet, VecDeque};

use ruvi_core::overlays::{DialogChoice, DialogSnapshot};
use ruvi_protocols::jsonrpc::{ResponseError, error_codes};
use ruvi_protocols::plugin::{UiConfirmParams, UiConfirmResult};
use ruvi_protocols::plugin_host::HostCall;

#[path = "confirm_validate.rs"]
mod validate;

use validate::build_prefix;
pub(super) use validate::build_prefixed_title;
pub use validate::{sanitize_line, validate_confirm};

use super::invalid;

/// Fewest choices a `ui/confirm` request may offer.
pub const MIN_CONFIRM_CHOICES: usize = 1;
/// Most choices a `ui/confirm` request may offer (keys `1`..=`9`).
pub const MAX_CONFIRM_CHOICES: usize = 9;
/// Longest allowed raw `title`, in Unicode scalar values.
pub const MAX_TITLE_CHARS: usize = 80;
/// Longest allowed raw `message`, in Unicode scalar values.
pub const MAX_MESSAGE_CHARS: usize = 2_000;
/// Longest allowed raw choice `label`, in Unicode scalar values.
pub const MAX_LABEL_CHARS: usize = 80;
/// Longest allowed choice `id` or `cancel_id`, in Unicode scalar values.
pub const MAX_ID_CHARS: usize = 64;
/// Most pending + active `ui/confirm` requests one plugin may hold at once.
pub const MAX_PENDING_PER_PLUGIN: usize = 16;

/// Mandatory prefix prepended to every plugin confirmation dialog title.
pub const PLUGIN_TITLE_PREFIX: &str = "Plugin ";

/// Monotonic identifier pairing [`ActivePluginConfirm`] with [`ConfirmQueue`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ConfirmToken(pub u64);

/// Ownership metadata for the plugin confirmation dialog currently on screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActivePluginConfirm {
    /// Internal token matching the active entry in [`ConfirmQueue`].
    pub token: ConfirmToken,
    /// Owning plugin name.
    pub plugin: String,
    /// Sanitized dialog title (always prefixed with `Plugin <name>: `).
    pub title: String,
}

/// A validated and sanitized `ui/confirm` request ready for [`DialogSnapshot`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValidatedConfirm {
    plugin: String,
    snapshot: DialogSnapshot,
    choice_ids: Vec<String>,
    cancel_id: Option<String>,
}

impl ValidatedConfirm {
    pub(super) const fn new(
        plugin: String,
        snapshot: DialogSnapshot,
        choice_ids: Vec<String>,
        cancel_id: Option<String>,
    ) -> Self {
        Self {
            plugin,
            snapshot,
            choice_ids,
            cancel_id,
        }
    }

    #[cfg(test)]
    /// Prefixed and sanitized dialog title.
    #[must_use]
    pub fn title(&self) -> &str {
        &self.snapshot.title
    }

    #[cfg(test)]
    /// Reusable [`DialogSnapshot`] representing this prompt.
    #[must_use]
    pub const fn snapshot(&self) -> &DialogSnapshot {
        &self.snapshot
    }

    /// The question for the plugin's own chat, title first. The chat names
    /// the plugin, so its title needs no prefix.
    pub(super) fn chat_text(&self) -> String {
        let title = &self.snapshot.title;
        let prefix = build_prefix(&self.plugin);
        let title = title.strip_prefix(&prefix).unwrap_or(title);
        let lines = std::iter::once(title).chain(self.snapshot.body.iter().map(String::as_str));
        lines.collect::<Vec<_>>().join("\n")
    }

    /// The answers, as the user reads them.
    pub(super) fn choices(&self) -> &[DialogChoice] {
        &self.snapshot.choices
    }

    /// The answer highlighted first.
    /// Shows the approve key on the yes of the question.
    pub(super) fn bind_approve(&mut self, key: char) {
        self.snapshot.bind_approve(key);
    }

    pub(super) const fn first_choice(&self) -> usize {
        self.snapshot.selected
    }

    /// Produces [`UiConfirmResult`] for a picked choice index.
    #[must_use]
    pub fn resolve_choice(&self, index: usize) -> Option<UiConfirmResult> {
        self.choice_ids.get(index).map(|id| UiConfirmResult {
            choice: Some(id.clone()),
        })
    }

    /// Produces [`UiConfirmResult`] when the user cancels (`Esc`/`q`/`<C-c>`).
    #[must_use]
    pub fn resolve_cancel(&self) -> UiConfirmResult {
        UiConfirmResult {
            choice: self.cancel_id.clone(),
        }
    }
}

/// Completed answer paired with `(plugin, request_id)` for the JSON-RPC reply.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfirmReply<R = u64> {
    /// Plugin that issued the `ui/confirm` call.
    pub plugin: String,
    /// Request identifier (the [`HostCall`] to answer, in the editor).
    pub request_id: R,
    /// Protocol result to serialize back to the plugin.
    pub result: UiConfirmResult,
}

impl ConfirmReply<HostCall> {
    /// Serializes `self.result` and sends the JSON-RPC response to the plugin.
    pub fn respond(self) {
        let payload = serde_json::to_value(&self.result)
            .map_err(|err| ResponseError::new(error_codes::INTERNAL_ERROR, err.to_string()));
        self.request_id.respond(payload);
    }
}

/// Requests cancelled when a plugin crashes or stops.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DroppedConfirms<R = u64> {
    /// Whether the active dialog belonged to the dropped plugin.
    pub active_dropped: bool,
    /// Every dropped `(plugin_name, request_id)` in FIFO order.
    pub dropped: Vec<(String, R)>,
}

impl<R> DroppedConfirms<R> {
    #[cfg(test)]
    /// Whether any active or queued confirm was dropped.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        !self.active_dropped && self.dropped.is_empty()
    }
}

impl DroppedConfirms<HostCall> {
    /// Replies with `REQUEST_CANCELLED` to every dropped call.
    pub fn cancel_all(self) {
        for (plugin, call) in self.dropped {
            call.respond(Err(ResponseError::new(
                error_codes::REQUEST_CANCELLED,
                format!("plugin `{plugin}` stopped before confirmation completed"),
            )));
        }
    }
}

#[derive(Debug)]
struct ActiveEntry<R> {
    token: ConfirmToken,
    request_id: R,
    validated: ValidatedConfirm,
}

impl<R> ActiveEntry<R> {
    fn metadata(&self) -> ActivePluginConfirm {
        ActivePluginConfirm {
            token: self.token,
            plugin: self.validated.plugin.clone(),
            title: self.validated.snapshot.title.clone(),
        }
    }

    fn into_reply(self, result: UiConfirmResult) -> ConfirmReply<R> {
        ConfirmReply {
            plugin: self.validated.plugin,
            request_id: self.request_id,
            result,
        }
    }
}

/// FIFO queue and active-dialog tracker for plugin `ui/confirm` calls.
#[derive(Debug)]
pub struct ConfirmQueue<R = u64> {
    next_token: u64,
    active: Option<ActiveEntry<R>>,
    pending: VecDeque<(R, ValidatedConfirm)>,
}

impl<R> Default for ConfirmQueue<R> {
    fn default() -> Self {
        Self::new()
    }
}

impl<R> ConfirmQueue<R> {
    /// Creates an empty confirmation queue.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            next_token: 1,
            active: None,
            pending: VecDeque::new(),
        }
    }

    #[cfg(test)]
    /// Validates `params` and appends the confirmation to the FIFO queue.
    pub fn enqueue(
        &mut self,
        plugin: impl AsRef<str>,
        request_id: R,
        params: &UiConfirmParams,
    ) -> Result<(), ResponseError> {
        let validated = validate_confirm(plugin.as_ref(), params)?;
        if self.count_for_plugin(&validated.plugin) >= MAX_PENDING_PER_PLUGIN {
            return Err(queue_full_error(&validated.plugin));
        }
        self.pending.push_back((request_id, validated));
        Ok(())
    }

    /// Takes the oldest queued confirmation, of the plugin `of` when given,
    /// and marks it active when idle.
    pub fn activate_next(
        &mut self,
        of: Option<&str>,
    ) -> Option<(ActivePluginConfirm, DialogSnapshot)> {
        if self.active.is_some() {
            return None;
        }
        let mut waiting = self.pending.iter();
        let next = waiting.position(|(_, asked)| of.is_none_or(|of| asked.plugin == of))?;
        let (request_id, validated) = self.pending.remove(next)?;
        let token = ConfirmToken(self.next_token);
        self.next_token = self.next_token.wrapping_add(1).max(1);
        let snapshot = validated.snapshot.clone();
        let entry = self.active.insert(ActiveEntry {
            token,
            request_id,
            validated,
        });
        Some((entry.metadata(), snapshot))
    }

    /// Puts the active confirmation back at the front of the queue, to be
    /// asked again later.
    pub fn put_back(&mut self) {
        if let Some(entry) = self.active.take() {
            self.pending.push_front((entry.request_id, entry.validated));
        }
    }

    /// Completes the active confirmation matching `token` with `choice_index`.
    pub fn resolve_choice(
        &mut self,
        token: ConfirmToken,
        choice_index: usize,
    ) -> Option<ConfirmReply<R>> {
        let entry = self
            .active
            .take_if(|e| e.token == token && choice_index < e.validated.choice_ids.len())?;
        let result = entry.validated.resolve_choice(choice_index)?;
        Some(entry.into_reply(result))
    }

    /// Completes the active confirmation matching `token` as cancelled.
    pub fn resolve_cancel(&mut self, token: ConfirmToken) -> Option<ConfirmReply<R>> {
        let entry = self.active.take_if(|e| e.token == token)?;
        let result = entry.validated.resolve_cancel();
        Some(entry.into_reply(result))
    }

    /// Cancels and removes active and queued confirmations owned by `plugin`.
    pub fn drop_plugin(&mut self, plugin: &str) -> DroppedConfirms<R> {
        let mut dropped = Vec::new();
        let active_dropped = self
            .active
            .take_if(|e| e.validated.plugin == plugin)
            .map(|e| dropped.push((e.validated.plugin, e.request_id)))
            .is_some();
        let mut retained = VecDeque::with_capacity(self.pending.len());
        while let Some((request_id, validated)) = self.pending.pop_front() {
            if validated.plugin == plugin {
                dropped.push((validated.plugin, request_id));
            } else {
                retained.push_back((request_id, validated));
            }
        }
        self.pending = retained;
        DroppedConfirms {
            active_dropped,
            dropped,
        }
    }

    #[cfg(test)]
    /// Metadata of the active confirmation, if any.
    #[must_use]
    pub fn active(&self) -> Option<ActivePluginConfirm> {
        self.active.as_ref().map(ActiveEntry::metadata)
    }

    #[cfg(test)]
    /// Whether a plugin confirmation is currently active.
    #[must_use]
    pub const fn has_active(&self) -> bool {
        self.active.is_some()
    }

    #[cfg(test)]
    /// Number of queued (not yet active) confirmations.
    #[must_use]
    pub fn pending_len(&self) -> usize {
        self.pending.len()
    }

    #[cfg(test)]
    /// Whether there are neither active nor pending confirmations.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.active.is_none() && self.pending.is_empty()
    }

    /// Names of all plugins with an active or queued confirmation.
    #[must_use]
    pub fn owners(&self) -> BTreeSet<&str> {
        self.plugin_names().collect()
    }

    fn count_for_plugin(&self, plugin: &str) -> usize {
        self.plugin_names().filter(|&p| p == plugin).count()
    }

    fn plugin_names(&self) -> impl Iterator<Item = &str> {
        self.active
            .iter()
            .map(|e| e.validated.plugin.as_str())
            .chain(self.pending.iter().map(|(_, v)| v.plugin.as_str()))
    }
}

impl ConfirmQueue<HostCall> {
    /// Parses, validates, and enqueues a `ui/confirm` [`HostCall`].
    /// Invalid params or queue overflow are answered immediately.
    pub fn enqueue_host_call(&mut self, call: HostCall) -> bool {
        let question = serde_json::from_value::<UiConfirmParams>(call.params.clone())
            .map_err(|err| invalid(format!("bad ui/confirm params: {err}")));
        self.enqueue_question(call, question)
    }

    /// Validates and enqueues the `question` that `call` puts to the user.
    /// A bad one is answered immediately, and so is one too many.
    pub fn enqueue_question(
        &mut self,
        call: HostCall,
        question: Result<UiConfirmParams, ResponseError>,
    ) -> bool {
        let ready = question
            .and_then(|params| validate_confirm(&call.plugin, &params))
            .and_then(|v| {
                if self.count_for_plugin(&v.plugin) >= MAX_PENDING_PER_PLUGIN {
                    Err(queue_full_error(&v.plugin))
                } else {
                    Ok(v)
                }
            });
        match ready {
            Ok(validated) => {
                self.pending.push_back((call, validated));
                true
            }
            Err(err) => {
                call.respond(Err(err));
                false
            }
        }
    }
}

fn queue_full_error(plugin: &str) -> ResponseError {
    ResponseError::new(
        error_codes::REQUEST_FAILED,
        format!("plugin `{plugin}` reached {MAX_PENDING_PER_PLUGIN} pending confirms"),
    )
}

#[cfg(test)]
#[path = "confirm_tests.rs"]
mod tests;
