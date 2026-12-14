//! Validation, anti-spoofing, and FIFO queueing for external plugin
//! `ui/confirm` dialogs on top of Ruvi's reusable [`DialogSnapshot`]
//! (`docs/decisions/0010-reusable-ui-components.md`).

use std::collections::{BTreeSet, VecDeque};

use ruvi_core::overlays::{DialogChoice, DialogSnapshot};
use ruvi_protocols::jsonrpc::{ResponseError, error_codes};
use ruvi_protocols::plugin::{ConfirmChoice, UiConfirmParams, UiConfirmResult};
use ruvi_protocols::plugin_host::HostCall;
use ruvi_tui::ui::is_unsafe_control;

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
const PLUGIN_TITLE_SEPARATOR: &str = ": ";
const DEFAULT_CONFIRM_TITLE: &str = "Confirm";
const UNKNOWN_PLUGIN_NAME: &str = "unknown";
/// Keys hard-wired to navigation/cancel in every dialog (`j`, `k`, `q`).
const RESERVED_SHORTCUTS: [char; 3] = ['j', 'k', 'q'];
const DECIMAL_RADIX: u32 = 10;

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
    /// Prefixed and sanitized dialog title.
    #[cfg_attr(not(test), expect(dead_code, reason = "wired in Wave 3"))]
    #[must_use]
    pub fn title(&self) -> &str {
        &self.snapshot.title
    }

    /// Reusable [`DialogSnapshot`] representing this prompt.
    #[cfg_attr(not(test), expect(dead_code, reason = "wired in Wave 3"))]
    #[must_use]
    pub const fn snapshot(&self) -> &DialogSnapshot {
        &self.snapshot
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
    /// Request identifier (or [`HostCall`] in Wave 3).
    pub request_id: R,
    /// Protocol result to serialize back to the plugin.
    pub result: UiConfirmResult,
}

impl ConfirmReply<HostCall> {
    /// Serializes `self.result` and sends the JSON-RPC response to the plugin.
    #[expect(dead_code, reason = "wired into external plugin dispatch in Wave 3")]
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
    /// Whether any active or queued confirm was dropped.
    #[cfg_attr(not(test), expect(dead_code, reason = "wired in Wave 3"))]
    #[must_use]
    pub fn is_empty(&self) -> bool {
        !self.active_dropped && self.dropped.is_empty()
    }
}

impl DroppedConfirms<HostCall> {
    /// Replies with `REQUEST_CANCELLED` to every dropped call.
    #[expect(dead_code, reason = "wired into external plugin lifecycle in Wave 3")]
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

    /// Validates `params` and appends the confirmation to the FIFO queue.
    #[cfg_attr(not(test), expect(dead_code, reason = "wired in Wave 3"))]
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

    /// Pops the oldest queued confirmation and marks it active when idle.
    pub fn activate_next(&mut self) -> Option<(ActivePluginConfirm, DialogSnapshot)> {
        if self.active.is_some() {
            return None;
        }
        let (request_id, validated) = self.pending.pop_front()?;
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

    /// Metadata of the active confirmation, if any.
    #[cfg_attr(not(test), expect(dead_code, reason = "wired in Wave 3"))]
    #[must_use]
    pub fn active(&self) -> Option<ActivePluginConfirm> {
        self.active.as_ref().map(ActiveEntry::metadata)
    }

    /// Whether a plugin confirmation is currently active.
    #[cfg_attr(not(test), expect(dead_code, reason = "wired in Wave 3"))]
    #[must_use]
    pub const fn has_active(&self) -> bool {
        self.active.is_some()
    }

    /// Number of queued (not yet active) confirmations.
    #[cfg_attr(not(test), expect(dead_code, reason = "wired in Wave 3"))]
    #[must_use]
    pub fn pending_len(&self) -> usize {
        self.pending.len()
    }

    /// Whether there are neither active nor pending confirmations.
    #[cfg_attr(not(test), expect(dead_code, reason = "wired in Wave 3"))]
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.active.is_none() && self.pending.is_empty()
    }

    /// Names of all plugins with an active or queued confirmation.
    #[cfg_attr(not(test), expect(dead_code, reason = "wired in Wave 3"))]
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
    #[expect(dead_code, reason = "wired into external plugin dispatch in Wave 3")]
    pub fn enqueue_host_call(&mut self, call: HostCall) -> bool {
        let ready = serde_json::from_value::<UiConfirmParams>(call.params.clone())
            .map_err(|err| invalid(format!("bad ui/confirm params: {err}")))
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

/// Validates and sanitizes a `ui/confirm` request into an anti-spoofed
/// [`DialogSnapshot`].
pub fn validate_confirm(
    plugin: &str,
    params: &UiConfirmParams,
) -> Result<ValidatedConfirm, ResponseError> {
    check_max_chars(&params.title, MAX_TITLE_CHARS, "title")?;
    check_max_chars(&params.message, MAX_MESSAGE_CHARS, "message")?;
    if !(MIN_CONFIRM_CHOICES..=MAX_CONFIRM_CHOICES).contains(&params.choices.len()) {
        return Err(invalid(format!(
            "`choices` must have {MIN_CONFIRM_CHOICES}..={MAX_CONFIRM_CHOICES} items"
        )));
    }
    let (choices, choice_ids) = validate_choices(&params.choices)?;
    let cancel_id = params
        .cancel_id
        .as_deref()
        .map(|id| validate_identifier(id, "cancel_id").map(|()| id.to_owned()))
        .transpose()?;
    let cancel_index = cancel_id
        .as_deref()
        .and_then(|id| choice_ids.iter().position(|cid| cid == id))
        .unwrap_or_else(|| choice_ids.len().saturating_sub(1));
    let snapshot = DialogSnapshot::new(
        build_prefixed_title(plugin, &params.title),
        sanitize_message(&params.message),
        choices,
        cancel_index,
    );
    Ok(ValidatedConfirm {
        plugin: plugin.to_owned(),
        snapshot,
        choice_ids,
        cancel_id,
    })
}

/// Strips C0, DEL, C1, and `BiDi` control characters from a single-line string.
#[must_use]
pub fn sanitize_line(input: &str) -> String {
    input
        .chars()
        .filter_map(|ch| {
            (ch == '\t')
                .then_some(' ')
                .or_else(|| (!is_unsafe_control(ch)).then_some(ch))
        })
        .collect()
}

/// Sanitizes a multi-line message, preserving safe newlines (`\n`) as
/// paragraph breaks while stripping C0, DEL, C1, and `BiDi` control characters.
#[must_use]
pub fn sanitize_message(input: &str) -> Vec<String> {
    input
        .replace("\r\n", "\n")
        .split('\n')
        .map(sanitize_line)
        .filter(|line| !line.trim().is_empty())
        .collect()
}

fn validate_choices(
    raw_choices: &[ConfirmChoice],
) -> Result<(Vec<DialogChoice>, Vec<String>), ResponseError> {
    let mut seen_ids = BTreeSet::new();
    let mut used_shortcuts = BTreeSet::new();
    let mut dialog_choices = Vec::with_capacity(raw_choices.len());
    let mut choice_ids = Vec::with_capacity(raw_choices.len());

    for (idx, choice) in raw_choices.iter().enumerate() {
        validate_identifier(&choice.id, "choice.id")?;
        if !seen_ids.insert(choice.id.as_str()) {
            return Err(invalid(format!("duplicate choice id `{}`", choice.id)));
        }
        check_max_chars(&choice.label, MAX_LABEL_CHARS, "choice.label")?;
        let clean_label = sanitize_line(&choice.label).trim().to_owned();
        if clean_label.is_empty() {
            return Err(invalid(format!("choice `{}` label is empty", choice.id)));
        }
        let shortcut = resolve_shortcut(choice.shortcut, idx, &mut used_shortcuts)?;
        dialog_choices.push(DialogChoice::new(clean_label, shortcut));
        choice_ids.push(choice.id.clone());
    }
    Ok((dialog_choices, choice_ids))
}

fn resolve_shortcut(
    requested: Option<char>,
    index: usize,
    used_shortcuts: &mut BTreeSet<char>,
) -> Result<Option<char>, ResponseError> {
    let default_digit = u32::try_from(index + 1)
        .ok()
        .and_then(|n| char::from_digit(n, DECIMAL_RADIX));
    let Some(ch) = requested else {
        return Ok(default_digit);
    };
    if is_unsafe_control(ch) || ch.is_whitespace() {
        return Err(invalid("choice shortcut must be printable non-whitespace"));
    }
    let lower = ch.to_ascii_lowercase();
    let blocked = RESERVED_SHORTCUTS.contains(&lower)
        || (ch.is_ascii_digit() && Some(ch) != default_digit)
        || !used_shortcuts.insert(lower);
    Ok(if blocked { default_digit } else { Some(ch) })
}

fn check_max_chars(text: &str, max: usize, field: &str) -> Result<(), ResponseError> {
    if text.chars().count() > max {
        return Err(invalid(format!("`{field}` exceeds {max} chars")));
    }
    Ok(())
}

fn validate_identifier(id: &str, field: &str) -> Result<(), ResponseError> {
    if id.trim().is_empty() {
        return Err(invalid(format!("`{field}` must not be empty")));
    }
    check_max_chars(id, MAX_ID_CHARS, field)?;
    if id.chars().any(is_unsafe_control) {
        return Err(invalid(format!("`{field}` contains control characters")));
    }
    Ok(())
}

fn build_prefixed_title(plugin: &str, raw_title: &str) -> String {
    let (safe_plugin, safe_title) = (sanitize_line(plugin), sanitize_line(raw_title));
    let plugin_label = non_empty(safe_plugin.trim(), UNKNOWN_PLUGIN_NAME);
    let title_body = non_empty(safe_title.trim(), DEFAULT_CONFIRM_TITLE);
    format!("{PLUGIN_TITLE_PREFIX}{plugin_label}{PLUGIN_TITLE_SEPARATOR}{title_body}")
}

const fn non_empty<'a>(s: &'a str, fallback: &'static str) -> &'a str {
    if s.is_empty() { fallback } else { s }
}

fn queue_full_error(plugin: &str) -> ResponseError {
    ResponseError::new(
        error_codes::REQUEST_FAILED,
        format!("plugin `{plugin}` reached {MAX_PENDING_PER_PLUGIN} pending confirms"),
    )
}

fn invalid(message: impl Into<String>) -> ResponseError {
    ResponseError::new(error_codes::INVALID_PARAMS, message)
}

#[cfg(test)]
#[path = "confirm_tests.rs"]
mod tests;
