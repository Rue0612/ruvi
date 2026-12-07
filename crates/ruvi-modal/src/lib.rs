#![forbid(unsafe_code)]
//! Modal editing engine, layered keymap scopes, and typed actions for Ruvi.
//!
//! This crate sits on top of [`ruvi_core`] without terminal or async-runtime
//! dependencies, providing deterministic Vim-compatible mode handling,
//! layered keymap resolution, Ex command parsing/execution, and extensible
//! operator hooks.

pub mod actions;
pub mod scopes;

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ruvi_core::buffer::Buffer;
use ruvi_core::coords::{ByteIdx, CharIdx};
use ruvi_core::editor::{BufferId, CmdlineSnapshot, EditorState};
use ruvi_core::tx::{ChangeSet, Edit, Transaction, TxOrigin, UndoGroupId};
use unicode_segmentation::UnicodeSegmentation;

pub use actions::{
    Action, CommandId, Direction, InsertPos, ModalError, Mode, OperatorContext, OperatorHook,
    OperatorHookId, VisualKind,
};
pub use scopes::{
    KeyCode, KeyModifiers, KeyPress, KeyResolution, KeyScope, KeySequence, KeymapEntry,
    KeymapRegistry, ScopeContext,
};

/// Default pending-key timeout (`timeoutlen = 300ms`).
pub const DEFAULT_TIMEOUTLEN: Duration = Duration::from_millis(300);

/// Returns the crate version string for `ruvi-modal`.
#[must_use]
pub const fn modal_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// Result returned by [`ModalEngine::execute_action`] describing host-level side effects.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DispatchOutcome {
    /// Continue editing normally.
    Continue,
    /// Exit the editor cleanly with status code `0` (`:q`, `:q!`, `:wq`).
    Quit,
    /// Exit the editor immediately with status code `1` (`:cq`).
    CQuit,
    /// Line-wrapping was toggled on the active window to the given boolean state.
    ToggleWrap(bool),
    /// Host should move focus to an adjacent split window in the given direction.
    FocusWindow(Direction),
    /// Host should suspend the terminal process (`<C-z>` / `SIGTSTP`).
    Suspend,
    /// Host-handled custom command identifier emitted by a keybinding.
    Custom(CommandId),
}

impl DispatchOutcome {
    /// Returns the process exit code if this outcome terminates the editor.
    #[must_use]
    pub const fn exit_code(&self) -> Option<i32> {
        match self {
            Self::Quit => Some(0),
            Self::CQuit => Some(1),
            _ => None,
        }
    }
}

/// Parsed Ex (`:`) command representation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExCommand {
    /// Empty command line (`:<CR>`), which performs no action.
    NoOp,
    /// Quit cleanly if no buffers have unsaved changes (`:q` / `:quit`).
    Quit,
    /// Force quit discarding unsaved changes (`:q!` / `:quit!`).
    ForceQuit,
    /// Write the active buffer to its bound path or an explicit path (`:w [path]`).
    Write(Option<String>),
    /// Force write the active buffer (`:w! [path]`).
    ForceWrite(Option<String>),
    /// Write the active buffer and quit (`:wq`).
    WriteQuit,
    /// Force write the active buffer and quit (`:wq!`).
    ForceWriteQuit,
    /// Write the active buffer only if modified, then quit (`:x` / `:xit`).
    Exit,
    /// Force write the active buffer only if modified, then quit (`:x!` / `:xit!`).
    ForceExit,
    /// Abort and quit immediately with exit code `1` (`:cq` / `:cquit`).
    CQuit,
    /// Clear active search highlighting (`:noh` / `:nohlsearch`).
    NoHighlight,
}

impl ExCommand {
    /// Parses a Command-mode input string (with or without leading `':'`) into an [`ExCommand`].
    pub fn parse(raw: &str) -> Result<Self, ModalError> {
        let trimmed = raw.trim();
        let body = trimmed.strip_prefix(':').unwrap_or(trimmed).trim();
        if body.is_empty() {
            return Ok(Self::NoOp);
        }

        let (cmd, rest) = match body.find(char::is_whitespace) {
            Some(idx) => (&body[..idx], body[idx..].trim()),
            None => (body, ""),
        };

        match cmd {
            "q" | "quit" => {
                if !rest.is_empty() {
                    return Err(ModalError::InvalidCommandArgs(format!(
                        ":{cmd} does not accept arguments"
                    )));
                }
                Ok(Self::Quit)
            }
            "q!" | "quit!" => {
                if !rest.is_empty() {
                    return Err(ModalError::InvalidCommandArgs(format!(
                        ":{cmd} does not accept arguments"
                    )));
                }
                Ok(Self::ForceQuit)
            }
            "w" | "write" => {
                let path = if rest.is_empty() {
                    None
                } else {
                    Some(rest.to_owned())
                };
                Ok(Self::Write(path))
            }
            "w!" | "write!" => {
                let path = if rest.is_empty() {
                    None
                } else {
                    Some(rest.to_owned())
                };
                Ok(Self::ForceWrite(path))
            }
            "wq" => {
                if !rest.is_empty() {
                    return Err(ModalError::InvalidCommandArgs(format!(
                        ":{cmd} does not accept arguments"
                    )));
                }
                Ok(Self::WriteQuit)
            }
            "wq!" => {
                if !rest.is_empty() {
                    return Err(ModalError::InvalidCommandArgs(format!(
                        ":{cmd} does not accept arguments"
                    )));
                }
                Ok(Self::ForceWriteQuit)
            }
            "x" | "xit" => {
                if !rest.is_empty() {
                    return Err(ModalError::InvalidCommandArgs(format!(
                        ":{cmd} does not accept arguments"
                    )));
                }
                Ok(Self::Exit)
            }
            "x!" | "xit!" => {
                if !rest.is_empty() {
                    return Err(ModalError::InvalidCommandArgs(format!(
                        ":{cmd} does not accept arguments"
                    )));
                }
                Ok(Self::ForceExit)
            }
            "cq" | "cquit" => {
                if !rest.is_empty() {
                    return Err(ModalError::InvalidCommandArgs(format!(
                        ":{cmd} does not accept arguments"
                    )));
                }
                Ok(Self::CQuit)
            }
            "noh" | "nohlsearch" => {
                if !rest.is_empty() {
                    return Err(ModalError::InvalidCommandArgs(format!(
                        ":{cmd} does not accept arguments"
                    )));
                }
                Ok(Self::NoHighlight)
            }
            _ => Err(ModalError::UnknownCommand(cmd.to_owned())),
        }
    }

    /// Converts this [`ExCommand`] into its corresponding [`Action`], if one exists.
    #[must_use]
    pub fn to_action(&self) -> Option<Action> {
        match self {
            Self::NoOp => Some(Action::NoOp),
            Self::Quit => Some(Action::Quit),
            Self::ForceQuit => Some(Action::ForceQuit),
            Self::Write(path) => Some(Action::Write(path.clone())),
            Self::WriteQuit => Some(Action::WriteQuit),
            Self::CQuit => Some(Action::CQuit),
            Self::NoHighlight => Some(Action::ClearSearchHighlight),
            Self::ForceWrite(_) | Self::ForceWriteQuit | Self::Exit | Self::ForceExit => None,
        }
    }
}

/// Immutable snapshot of [`ModalEngine`] state for statusline, cmdline, and UI rendering.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModalState {
    /// Active modal editing mode.
    pub mode: Mode,
    /// Accumulated numeric count prefix, if any.
    pub count: Option<usize>,
    /// Currently buffered multi-key sequence waiting for completion or timeout.
    pub pending_keys: KeySequence,
    /// Active Ex command-line snapshot when in [`Mode::Command`].
    pub cmdline: Option<CmdlineSnapshot>,
    /// Current status or error message displayed in the command-line area.
    pub status_message: Option<String>,
    /// Whether search highlighting is currently active.
    pub search_highlight_active: bool,
}

/// Deterministic Vim-compatible modal state machine, keymap resolver, and action dispatcher.
pub struct ModalEngine {
    mode: Mode,
    count: Option<usize>,
    pending_keys: KeySequence,
    pending_started_at: Option<Instant>,
    timeoutlen: Duration,
    cmdline: String,
    cmdline_cursor: usize,
    status_message: Option<String>,
    search_highlight_active: bool,
    insert_undo_group: Option<UndoGroupId>,
    pending_autoindent_row: Option<usize>,
    registry: KeymapRegistry,
    operator_hooks: HashMap<OperatorHookId, Arc<dyn OperatorHook>>,
    last_scope_ctx: Option<ScopeContext>,
    last_buffer_id: Option<BufferId>,
    last_cursor: Option<CharIdx>,
    curswant: Option<usize>,
}

impl Default for ModalEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl ModalEngine {
    /// Creates a new [`ModalEngine`] initialized to [`Mode::Normal`] with
    /// `timeoutlen = 300ms` and default Global Normal keybindings.
    #[must_use]
    pub fn new() -> Self {
        let mut registry = KeymapRegistry::new();
        register_default_bindings(&mut registry);
        Self {
            mode: Mode::Normal,
            count: None,
            pending_keys: KeySequence::new(),
            pending_started_at: None,
            timeoutlen: DEFAULT_TIMEOUTLEN,
            cmdline: String::new(),
            cmdline_cursor: 0,
            status_message: None,
            search_highlight_active: false,
            insert_undo_group: None,
            pending_autoindent_row: None,
            registry,
            operator_hooks: HashMap::new(),
            last_scope_ctx: None,
            last_buffer_id: None,
            last_cursor: None,
            curswant: None,
        }
    }

    /// Returns the current [`Mode`].
    #[must_use]
    pub const fn mode(&self) -> Mode {
        self.mode
    }

    /// Returns the currently accumulated Normal-mode numeric count, if any.
    #[must_use]
    pub const fn count(&self) -> Option<usize> {
        self.count
    }

    /// Returns the currently buffered pending key sequence.
    #[must_use]
    pub const fn pending_keys(&self) -> &KeySequence {
        &self.pending_keys
    }

    /// Returns the configured pending-key timeout (`timeoutlen`).
    #[must_use]
    pub const fn timeoutlen(&self) -> Duration {
        self.timeoutlen
    }

    /// Sets the pending-key timeout (`timeoutlen`).
    pub const fn set_timeoutlen(&mut self, timeoutlen: Duration) {
        self.timeoutlen = timeoutlen;
    }

    /// Returns the current status or error message, if any.
    #[must_use]
    pub fn status_message(&self) -> Option<&str> {
        self.status_message.as_deref()
    }

    /// Sets or clears the status message.
    pub fn set_status_message(&mut self, msg: Option<String>) {
        self.status_message = msg;
    }

    /// Returns `true` if search match highlighting is currently active.
    #[must_use]
    pub const fn search_highlight_active(&self) -> bool {
        self.search_highlight_active
    }

    /// Sets whether search match highlighting is active.
    pub const fn set_search_highlight_active(&mut self, active: bool) {
        self.search_highlight_active = active;
    }

    /// Returns the active [`UndoGroupId`] for the current Insert session, if in Insert mode.
    #[must_use]
    pub const fn insert_undo_group(&self) -> Option<UndoGroupId> {
        self.insert_undo_group
    }

    /// Returns a shared reference to the [`KeymapRegistry`].
    #[must_use]
    pub const fn registry(&self) -> &KeymapRegistry {
        &self.registry
    }

    /// Returns a mutable reference to the [`KeymapRegistry`].
    pub const fn registry_mut(&mut self) -> &mut KeymapRegistry {
        &mut self.registry
    }

    /// Registers an extensible [`OperatorHook`] keyed by its [`OperatorHookId`].
    pub fn register_operator_hook(&mut self, hook: Arc<dyn OperatorHook>) {
        self.operator_hooks.insert(hook.id().clone(), hook);
    }

    /// Unregisters an [`OperatorHook`] by ID, returning it if it was present.
    pub fn unregister_operator_hook(
        &mut self,
        id: &OperatorHookId,
    ) -> Option<Arc<dyn OperatorHook>> {
        self.operator_hooks.remove(id)
    }

    /// Returns a registered [`OperatorHook`] by ID, if present.
    #[must_use]
    pub fn operator_hook(&self, id: &OperatorHookId) -> Option<&Arc<dyn OperatorHook>> {
        self.operator_hooks.get(id)
    }

    /// Returns an immutable [`CmdlineSnapshot`] when [`Mode::Command`] is active.
    #[must_use]
    pub fn cmdline_snapshot(&self) -> Option<CmdlineSnapshot> {
        if self.mode == Mode::Command {
            Some(CmdlineSnapshot {
                prompt: ':',
                text: self.cmdline.clone(),
                cursor_byte: self.cmdline_cursor,
            })
        } else {
            None
        }
    }

    /// Returns an immutable [`ModalState`] snapshot of the engine.
    #[must_use]
    pub fn state(&self) -> ModalState {
        ModalState {
            mode: self.mode,
            count: self.count,
            pending_keys: self.pending_keys.clone(),
            cmdline: self.cmdline_snapshot(),
            status_message: self.status_message.clone(),
            search_highlight_active: self.search_highlight_active,
        }
    }

    /// Returns the remaining duration until the pending key sequence times out,
    /// or `None` if no key sequence is pending (allowing the event loop to stay idle at 0% CPU).
    #[must_use]
    pub fn pending_timeout(&self) -> Option<Duration> {
        if self.pending_keys.is_empty() {
            return None;
        }
        let started = self.pending_started_at?;
        Some(self.timeoutlen.saturating_sub(started.elapsed()))
    }

    /// Flushes the pending key sequence when `timeoutlen` expires and returns any
    /// resolved fallback [`Action`]s.
    pub fn on_timeout(&mut self) -> Vec<Action> {
        if self.pending_keys.is_empty() {
            self.pending_started_at = None;
            return Vec::new();
        }

        let seq = std::mem::take(&mut self.pending_keys);
        self.pending_started_at = None;
        let count = self.count.take();

        let ctx = self
            .last_scope_ctx
            .clone()
            .unwrap_or_else(|| ScopeContext::new(BufferId(1)));
        let scopes = ctx.scopes_in_order(self.mode);

        if let Some(action) = self.registry.resolve_exact(&scopes, seq.as_slice()) {
            return vec![apply_count_to_action(action, count)];
        }

        match self.mode {
            Mode::Normal | Mode::Visual(_) | Mode::OperatorPending => {
                if self.mode == Mode::Normal
                    && seq.len() == 1
                    && let Some(action) = builtin_normal_single_key(seq.as_slice()[0], count)
                {
                    return vec![action];
                }
                Vec::new()
            }
            Mode::Insert | Mode::Select => {
                let mut actions = Vec::new();
                if let Some((prefix_len, exact_action)) =
                    longest_exact_prefix(&self.registry, &scopes, seq.as_slice())
                {
                    actions.push(exact_action);
                    for &rem in &seq.as_slice()[prefix_len..] {
                        actions.extend(self.handle_insert_key(rem, &ctx));
                    }
                    return actions;
                }
                if let Some((&first, rest)) = seq.as_slice().split_first() {
                    if let Some(fallback) = builtin_insert_single_key(first) {
                        actions.push(fallback);
                    }
                    for &rem in rest {
                        actions.extend(self.handle_insert_key(rem, &ctx));
                    }
                }
                actions
            }
            Mode::Command => {
                let mut actions = Vec::new();
                if let Some((prefix_len, exact_action)) =
                    longest_exact_prefix(&self.registry, &scopes, seq.as_slice())
                {
                    actions.push(exact_action);
                    for &rem in &seq.as_slice()[prefix_len..] {
                        actions.extend(self.handle_command_key(rem, &ctx));
                    }
                    return actions;
                }
                if let Some((&first, rest)) = seq.as_slice().split_first() {
                    if let Some(fallback) = builtin_command_single_key(first) {
                        actions.push(fallback);
                    }
                    for &rem in rest {
                        actions.extend(self.handle_command_key(rem, &ctx));
                    }
                }
                actions
            }
        }
    }

    /// Translates a normalized [`KeyPress`] under `ctx` into zero or more [`Action`]s.
    pub fn handle_key(&mut self, key: KeyPress, ctx: &ScopeContext) -> Vec<Action> {
        let key = key.normalized();
        self.last_scope_ctx = Some(ctx.clone());

        match self.mode {
            Mode::Normal | Mode::Visual(_) | Mode::OperatorPending => {
                self.handle_normal_key(key, ctx)
            }
            Mode::Insert | Mode::Select => self.handle_insert_key(key, ctx),
            Mode::Command => self.handle_command_key(key, ctx),
        }
    }

    /// Handles bracketed-paste text by emitting an atomic [`Action::InsertPaste`] in Insert mode,
    /// or sanitized [`Action::CommandInput`] characters in Command mode.
    pub fn handle_paste(&mut self, text: String) -> Vec<Action> {
        match self.mode {
            Mode::Insert | Mode::Select => {
                if text.is_empty() {
                    Vec::new()
                } else {
                    vec![Action::InsertPaste(text)]
                }
            }
            Mode::Command => text
                .chars()
                .filter(|&ch| ch != '\n' && ch != '\r' && !ch.is_control())
                .map(Action::CommandInput)
                .collect(),
            Mode::Normal | Mode::Visual(_) | Mode::OperatorPending => Vec::new(),
        }
    }

    fn handle_normal_key(&mut self, key: KeyPress, ctx: &ScopeContext) -> Vec<Action> {
        let scopes = ctx.scopes_in_order(self.mode);

        if self.pending_keys.is_empty() {
            // Check numeric count digit before fallback (unless a higher-priority binding exists).
            if let Some(digit) = count_digit_for(key, self.count.is_some())
                && matches!(
                    self.registry.resolve(&scopes, &[key]),
                    KeyResolution::Unmatched
                )
            {
                let next = self
                    .count
                    .unwrap_or(0)
                    .saturating_mul(10)
                    .saturating_add(digit);
                self.count = Some(next.min(1_000_000));
                return Vec::new();
            }

            match self.registry.resolve(&scopes, &[key]) {
                KeyResolution::Exact(action) => {
                    let count = self.count.take();
                    return vec![apply_count_to_action(action, count)];
                }
                KeyResolution::Pending => {
                    self.pending_keys.push(key);
                    self.pending_started_at = Some(Instant::now());
                    return Vec::new();
                }
                KeyResolution::Unmatched => {
                    if is_builtin_normal_prefix(key) {
                        self.pending_keys.push(key);
                        self.pending_started_at = Some(Instant::now());
                        return Vec::new();
                    }
                    let count = self.count.take();
                    return builtin_normal_single_key(key, count).into_iter().collect();
                }
            }
        }

        // Pending buffer is non-empty: try extending it with `key`.
        let mut candidate = self.pending_keys.clone();
        candidate.push(key);

        match self.registry.resolve(&scopes, candidate.as_slice()) {
            KeyResolution::Exact(action) => {
                self.pending_keys.clear();
                self.pending_started_at = None;
                let count = self.count.take();
                vec![apply_count_to_action(action, count)]
            }
            KeyResolution::Pending => {
                self.pending_keys = candidate;
                self.pending_started_at = Some(Instant::now());
                Vec::new()
            }
            KeyResolution::Unmatched => {
                // Check built-in multi-key sequences (currently `gg`).
                if candidate.as_slice() == [KeyPress::char('g'), KeyPress::char('g')] {
                    self.pending_keys.clear();
                    self.pending_started_at = None;
                    let count = self.count.take();
                    return vec![Action::BufferStart(count)];
                }

                // Flush an exact prefix from the prior pending buffer if one exists,
                // then re-process the trailing key(s).
                let prev = std::mem::take(&mut self.pending_keys);
                self.pending_started_at = None;
                let count = self.count.take();

                let mut actions = Vec::new();
                if let Some((prefix_len, exact_action)) =
                    longest_exact_prefix(&self.registry, &scopes, prev.as_slice())
                {
                    actions.push(apply_count_to_action(exact_action, count));
                    for &rem in &prev.as_slice()[prefix_len..] {
                        actions.extend(self.handle_normal_key(rem, ctx));
                    }
                    actions.extend(self.handle_normal_key(key, ctx));
                    return actions;
                }

                // If `prev` was a single key with a built-in fallback (e.g. a user bound `lx`),
                // flush that built-in action before re-processing `key`.
                if prev.len() == 1 && !is_builtin_normal_prefix(prev.as_slice()[0]) {
                    if let Some(fallback) = builtin_normal_single_key(prev.as_slice()[0], count) {
                        actions.push(fallback);
                    }
                    actions.extend(self.handle_normal_key(key, ctx));
                    return actions;
                }

                // If `<Esc>` was pressed to abort a pending sequence, drop both.
                if key == KeyPress::new(KeyCode::Esc, KeyModifiers::NONE) {
                    return Vec::new();
                }

                // Discard unmatched multi-key sequences (e.g. `<leader>u` + `j`) and
                // re-process `key`, while keeping Vim's `g` + unbound aborting both.
                if !(prev.len() == 1 && is_builtin_normal_prefix(prev.as_slice()[0])) {
                    return self.handle_normal_key(key, ctx);
                }

                Vec::new()
            }
        }
    }

    fn handle_insert_key(&mut self, key: KeyPress, ctx: &ScopeContext) -> Vec<Action> {
        // Allow Popup or Insert-mode scope bindings to intercept keys first.
        let scopes = ctx.scopes_in_order(self.mode);

        if self.pending_keys.is_empty() {
            match self.registry.resolve(&scopes, &[key]) {
                KeyResolution::Exact(action) => return vec![action],
                KeyResolution::Pending => {
                    self.pending_keys.push(key);
                    self.pending_started_at = Some(Instant::now());
                    return Vec::new();
                }
                KeyResolution::Unmatched => {
                    return builtin_insert_single_key(key).into_iter().collect();
                }
            }
        }

        let mut candidate = self.pending_keys.clone();
        candidate.push(key);

        match self.registry.resolve(&scopes, candidate.as_slice()) {
            KeyResolution::Exact(action) => {
                self.pending_keys.clear();
                self.pending_started_at = None;
                vec![action]
            }
            KeyResolution::Pending => {
                self.pending_keys = candidate;
                self.pending_started_at = Some(Instant::now());
                Vec::new()
            }
            KeyResolution::Unmatched => {
                let prev = std::mem::take(&mut self.pending_keys);
                self.pending_started_at = None;

                let mut actions = Vec::new();
                if let Some((prefix_len, exact_action)) =
                    longest_exact_prefix(&self.registry, &scopes, prev.as_slice())
                {
                    actions.push(exact_action);
                    for &rem in &prev.as_slice()[prefix_len..] {
                        actions.extend(self.handle_insert_key(rem, ctx));
                    }
                    actions.extend(self.handle_insert_key(key, ctx));
                    return actions;
                }

                if let Some((&first, rest)) = prev.as_slice().split_first() {
                    if let Some(fallback) = builtin_insert_single_key(first) {
                        actions.push(fallback);
                    }
                    for &rem in rest {
                        actions.extend(self.handle_insert_key(rem, ctx));
                    }
                }
                actions.extend(self.handle_insert_key(key, ctx));
                actions
            }
        }
    }

    fn handle_command_key(&mut self, key: KeyPress, ctx: &ScopeContext) -> Vec<Action> {
        let scopes = ctx.scopes_in_order(self.mode);

        if self.pending_keys.is_empty() {
            match self.registry.resolve(&scopes, &[key]) {
                KeyResolution::Exact(action) => return vec![action],
                KeyResolution::Pending => {
                    self.pending_keys.push(key);
                    self.pending_started_at = Some(Instant::now());
                    return Vec::new();
                }
                KeyResolution::Unmatched => {
                    return builtin_command_single_key(key).into_iter().collect();
                }
            }
        }

        let mut candidate = self.pending_keys.clone();
        candidate.push(key);

        match self.registry.resolve(&scopes, candidate.as_slice()) {
            KeyResolution::Exact(action) => {
                self.pending_keys.clear();
                self.pending_started_at = None;
                vec![action]
            }
            KeyResolution::Pending => {
                self.pending_keys = candidate;
                self.pending_started_at = Some(Instant::now());
                Vec::new()
            }
            KeyResolution::Unmatched => {
                let prev = std::mem::take(&mut self.pending_keys);
                self.pending_started_at = None;

                let mut actions = Vec::new();
                if let Some((prefix_len, exact_action)) =
                    longest_exact_prefix(&self.registry, &scopes, prev.as_slice())
                {
                    actions.push(exact_action);
                    for &rem in &prev.as_slice()[prefix_len..] {
                        actions.extend(self.handle_command_key(rem, ctx));
                    }
                    actions.extend(self.handle_command_key(key, ctx));
                    return actions;
                }

                if let Some((&first, rest)) = prev.as_slice().split_first() {
                    if let Some(fallback) = builtin_command_single_key(first) {
                        actions.push(fallback);
                    }
                    for &rem in rest {
                        actions.extend(self.handle_command_key(rem, ctx));
                    }
                }
                actions.extend(self.handle_command_key(key, ctx));
                actions
            }
        }
    }

    /// Executes a typed [`Action`] against `editor`, updating modal state and returning
    /// a [`DispatchOutcome`] for host-level effects.
    pub fn execute_action(
        &mut self,
        action: Action,
        editor: &mut EditorState,
    ) -> Result<DispatchOutcome, ModalError> {
        let active_buf = editor.active_buffer_id();
        let entry_cursor = editor.cursor();
        if self.last_buffer_id != Some(active_buf) || self.last_cursor != Some(entry_cursor) {
            self.curswant = None;
            if self.last_buffer_id != Some(active_buf) {
                self.pending_autoindent_row = None;
            }
        }
        let outcome = match action {
            // --- Motions ---
            Action::MoveLeft(count) => {
                self.move_horizontal(editor, -(count.max(1) as isize));
                Ok(DispatchOutcome::Continue)
            }
            Action::MoveRight(count) => {
                self.move_horizontal(editor, count.max(1) as isize);
                Ok(DispatchOutcome::Continue)
            }
            Action::MoveDown(count) => {
                self.move_vertical(editor, count.max(1) as isize);
                Ok(DispatchOutcome::Continue)
            }
            Action::MoveUp(count) => {
                self.move_vertical(editor, -(count.max(1) as isize));
                Ok(DispatchOutcome::Continue)
            }
            Action::WordForward(count) => {
                self.move_word_forward(editor, count.max(1));
                Ok(DispatchOutcome::Continue)
            }
            Action::WordBack(count) => {
                self.move_word_back(editor, count.max(1));
                Ok(DispatchOutcome::Continue)
            }
            Action::WordEnd(count) => {
                self.move_word_end(editor, count.max(1));
                Ok(DispatchOutcome::Continue)
            }
            Action::LineStart => {
                let (row, _) = cursor_row_char_col(editor);
                set_cursor_row_char_col(editor, row, 0);
                self.curswant = Some(0);
                Ok(DispatchOutcome::Continue)
            }
            Action::FirstNonBlank => {
                let (row, _) = cursor_row_char_col(editor);
                let lg = LineGraphemes::for_line(editor.active_buffer(), row);
                let g_col = lg.first_non_blank_normal_grapheme();
                let char_col = lg.grapheme_to_char_col(g_col, false);
                set_cursor_row_char_col(editor, row, char_col);
                self.curswant = Some(g_col);
                Ok(DispatchOutcome::Continue)
            }
            Action::LineEnd(count) => {
                let (row, _) = cursor_row_char_col(editor);
                let buf = editor.active_buffer();
                let last_row = buf.len_lines().max(1) - 1;
                let target_row = row
                    .saturating_add(count.max(1).saturating_sub(1))
                    .min(last_row);
                let lg = LineGraphemes::for_line(buf, target_row);
                let allow_eol = self.mode == Mode::Insert;
                let g_col = if allow_eol {
                    lg.len()
                } else {
                    lg.max_normal_grapheme()
                };
                let char_col = lg.grapheme_to_char_col(g_col, allow_eol);
                set_cursor_row_char_col(editor, target_row, char_col);
                self.curswant = Some(usize::MAX);
                Ok(DispatchOutcome::Continue)
            }
            Action::BufferStart(line_1based) => {
                let (cur_row, cur_char_col) = cursor_row_char_col(editor);
                let buf = editor.active_buffer();
                let cur_g =
                    LineGraphemes::for_line(buf, cur_row).char_col_to_grapheme(cur_char_col);
                let last_row = buf.len_lines().max(1) - 1;
                let target_row = match line_1based {
                    None => 0,
                    Some(n) => n.saturating_sub(1).min(last_row),
                };
                let want = self.curswant.unwrap_or(cur_g);
                let target_lg = LineGraphemes::for_line(buf, target_row);
                let g_col = want.min(target_lg.max_normal_grapheme());
                let char_col = target_lg.grapheme_to_char_col(g_col, false);
                set_cursor_row_char_col(editor, target_row, char_col);
                self.curswant = Some(want);
                Ok(DispatchOutcome::Continue)
            }
            Action::BufferEnd(line_1based) => {
                let (cur_row, cur_char_col) = cursor_row_char_col(editor);
                let buf = editor.active_buffer();
                let cur_g =
                    LineGraphemes::for_line(buf, cur_row).char_col_to_grapheme(cur_char_col);
                let last_row = buf.len_lines().max(1) - 1;
                let target_row = match line_1based {
                    None => last_row,
                    Some(n) => n.saturating_sub(1).min(last_row),
                };
                let want = self.curswant.unwrap_or(cur_g);
                let target_lg = LineGraphemes::for_line(buf, target_row);
                let g_col = want.min(target_lg.max_normal_grapheme());
                let char_col = target_lg.grapheme_to_char_col(g_col, false);
                set_cursor_row_char_col(editor, target_row, char_col);
                self.curswant = Some(want);
                Ok(DispatchOutcome::Continue)
            }

            // --- Mode & Editing ---
            Action::EnterInsert(pos) => {
                self.enter_insert(pos, editor)?;
                Ok(DispatchOutcome::Continue)
            }
            Action::ExitInsert => {
                self.exit_insert(editor)?;
                Ok(DispatchOutcome::Continue)
            }
            Action::InsertChar(ch) => {
                let mut buf = [0u8; 4];
                let text = ch.encode_utf8(&mut buf);
                self.insert_text(text, editor)?;
                Ok(DispatchOutcome::Continue)
            }
            Action::InsertPaste(text) => {
                let normalized = normalize_paste_newlines(&text);
                if !normalized.is_empty() {
                    self.insert_text(&normalized, editor)?;
                }
                Ok(DispatchOutcome::Continue)
            }
            Action::Backspace => {
                self.insert_backspace(editor)?;
                Ok(DispatchOutcome::Continue)
            }
            Action::Newline => {
                self.insert_newline(editor)?;
                Ok(DispatchOutcome::Continue)
            }
            Action::DeleteCharUnderCursor(count) => {
                self.delete_chars_under_cursor(editor, count.max(1))?;
                Ok(DispatchOutcome::Continue)
            }
            Action::ClearSearchHighlight => {
                self.search_highlight_active = false;
                self.status_message = None;
                Ok(DispatchOutcome::Continue)
            }

            // --- Command / Ex / Lifecycle ---
            Action::EnterCommand => {
                self.mode = Mode::Command;
                self.cmdline.clear();
                self.cmdline_cursor = 0;
                self.status_message = None;
                Ok(DispatchOutcome::Continue)
            }
            Action::CommandInput(ch) => {
                if self.mode == Mode::Command && !ch.is_control() {
                    let pos = self.cmdline_cursor.min(self.cmdline.len());
                    self.cmdline.insert(pos, ch);
                    self.cmdline_cursor = pos + ch.len_utf8();
                }
                Ok(DispatchOutcome::Continue)
            }
            Action::CommandBackspace => {
                if self.mode == Mode::Command {
                    if self.cmdline.is_empty() && self.cmdline_cursor == 0 {
                        self.mode = Mode::Normal;
                    } else if self.cmdline_cursor > 0 {
                        let cursor = self.cmdline_cursor.min(self.cmdline.len());
                        if let Some((prev_idx, _)) =
                            self.cmdline[..cursor].char_indices().next_back()
                        {
                            self.cmdline.remove(prev_idx);
                            self.cmdline_cursor = prev_idx;
                        }
                    }
                }
                Ok(DispatchOutcome::Continue)
            }
            Action::SubmitCommand => {
                let raw = std::mem::take(&mut self.cmdline);
                self.cmdline_cursor = 0;
                self.mode = Mode::Normal;

                match ExCommand::parse(&raw) {
                    Ok(cmd) => self.execute_ex_command(cmd, editor),
                    Err(err) => {
                        self.status_message = Some(err.to_string());
                        Err(err)
                    }
                }
            }
            Action::CancelCommand => {
                self.cmdline.clear();
                self.cmdline_cursor = 0;
                self.mode = Mode::Normal;
                Ok(DispatchOutcome::Continue)
            }
            Action::Quit => self.execute_ex_command(ExCommand::Quit, editor),
            Action::ForceQuit => self.execute_ex_command(ExCommand::ForceQuit, editor),
            Action::Write(path) => self.execute_ex_command(ExCommand::Write(path), editor),
            Action::WriteQuit => self.execute_ex_command(ExCommand::WriteQuit, editor),
            Action::CQuit => self.execute_ex_command(ExCommand::CQuit, editor),
            Action::ToggleWrap => {
                let wrapped = editor.toggle_wrap();
                self.status_message = Some(if wrapped {
                    "wrap enabled".to_owned()
                } else {
                    "wrap disabled".to_owned()
                });
                Ok(DispatchOutcome::ToggleWrap(wrapped))
            }
            Action::FocusWindow(dir) => Ok(DispatchOutcome::FocusWindow(dir)),
            Action::Suspend => Ok(DispatchOutcome::Suspend),
            Action::NoOp => Ok(DispatchOutcome::Continue),

            // --- Extensibility ---
            Action::Custom(id) => Ok(DispatchOutcome::Custom(id)),
            Action::OperatorHook(id) => {
                let Some(hook) = self.operator_hooks.get(&id).cloned() else {
                    return Err(ModalError::HookError(format!(
                        "unregistered operator hook: {}",
                        id.as_str()
                    )));
                };
                let mut ctx = OperatorContext {
                    buffer_id: editor.active_buffer_id(),
                    editor,
                    range: None,
                    count: 1,
                    register: None,
                };
                hook.execute(&mut ctx)?;
                Ok(DispatchOutcome::Continue)
            }
        }?;
        self.last_buffer_id = Some(editor.active_buffer_id());
        self.last_cursor = Some(editor.cursor());
        Ok(outcome)
    }

    fn execute_ex_command(
        &mut self,
        cmd: ExCommand,
        editor: &mut EditorState,
    ) -> Result<DispatchOutcome, ModalError> {
        match cmd {
            ExCommand::NoOp => Ok(DispatchOutcome::Continue),
            ExCommand::Quit => {
                if editor.any_dirty() {
                    let err = ModalError::DirtyBuffer;
                    self.status_message = Some(err.to_string());
                    Err(err)
                } else {
                    Ok(DispatchOutcome::Quit)
                }
            }
            ExCommand::ForceQuit => Ok(DispatchOutcome::Quit),
            ExCommand::Write(path) => {
                self.save_buffer(editor, path.as_deref(), false)?;
                Ok(DispatchOutcome::Continue)
            }
            ExCommand::ForceWrite(path) => {
                self.save_buffer(editor, path.as_deref(), true)?;
                Ok(DispatchOutcome::Continue)
            }
            ExCommand::WriteQuit => {
                self.save_buffer(editor, None, false)?;
                Ok(DispatchOutcome::Quit)
            }
            ExCommand::ForceWriteQuit => {
                self.save_buffer(editor, None, true)?;
                Ok(DispatchOutcome::Quit)
            }
            ExCommand::Exit => {
                if editor.active_buffer().is_dirty() {
                    self.save_buffer(editor, None, false)?;
                }
                if editor.any_dirty() {
                    let err = ModalError::DirtyBuffer;
                    self.status_message = Some(err.to_string());
                    Err(err)
                } else {
                    Ok(DispatchOutcome::Quit)
                }
            }
            ExCommand::ForceExit => {
                if editor.active_buffer().is_dirty() {
                    self.save_buffer(editor, None, true)?;
                }
                Ok(DispatchOutcome::Quit)
            }
            ExCommand::CQuit => Ok(DispatchOutcome::CQuit),
            ExCommand::NoHighlight => {
                self.search_highlight_active = false;
                self.status_message = None;
                Ok(DispatchOutcome::Continue)
            }
        }
    }

    fn save_buffer(
        &mut self,
        editor: &mut EditorState,
        path: Option<&str>,
        force: bool,
    ) -> Result<(), ModalError> {
        let target = path.map(Path::new);
        match editor.save_active(target, force) {
            Ok(saved_path) => {
                let buf = editor.active_buffer();
                let lines = buf.len_lines();
                let bytes = buf.len_bytes();
                self.status_message = Some(format!(
                    "\"{}\" {}L, {}B written",
                    saved_path.display(),
                    lines,
                    bytes
                ));
                Ok(())
            }
            Err(io_err) => {
                let err = ModalError::Io(io_err);
                self.status_message = Some(err.to_string());
                Err(err)
            }
        }
    }

    fn move_horizontal(&mut self, editor: &mut EditorState, delta: isize) {
        let allow_eol = self.mode == Mode::Insert;
        let (row, cur_char_col) = cursor_row_char_col(editor);
        let lg = LineGraphemes::for_line(editor.active_buffer(), row);
        let g_col = lg.char_col_to_grapheme(cur_char_col);
        let max_g = if allow_eol {
            lg.len()
        } else {
            lg.max_normal_grapheme()
        };
        let new_g = if delta < 0 {
            g_col.saturating_sub(delta.unsigned_abs())
        } else {
            g_col.saturating_add(delta as usize).min(max_g)
        };
        let new_char_col = lg.grapheme_to_char_col(new_g, allow_eol);
        set_cursor_row_char_col(editor, row, new_char_col);
        self.curswant = Some(new_g);
        if self.mode == Mode::Insert {
            self.pending_autoindent_row = None;
        }
    }

    fn move_vertical(&mut self, editor: &mut EditorState, delta: isize) {
        let allow_eol = self.mode == Mode::Insert;
        let (row, cur_char_col) = cursor_row_char_col(editor);
        let buf = editor.active_buffer();
        let cur_g = LineGraphemes::for_line(buf, row).char_col_to_grapheme(cur_char_col);
        let last_row = buf.len_lines().max(1) - 1;
        let want = self.curswant.unwrap_or(cur_g);
        let target_row = if delta < 0 {
            row.saturating_sub(delta.unsigned_abs())
        } else {
            row.saturating_add(delta as usize).min(last_row)
        };
        let target_lg = LineGraphemes::for_line(buf, target_row);
        let max_g = if allow_eol {
            target_lg.len()
        } else {
            target_lg.max_normal_grapheme()
        };
        let new_g = want.min(max_g);
        let new_char_col = target_lg.grapheme_to_char_col(new_g, allow_eol);
        set_cursor_row_char_col(editor, target_row, new_char_col);
        self.curswant = Some(want);
        if self.mode == Mode::Insert {
            self.pending_autoindent_row = None;
        }
    }

    fn move_word_forward(&mut self, editor: &mut EditorState, count: usize) {
        let (mut row, cur_char_col) = cursor_row_char_col(editor);
        let buf = editor.active_buffer();
        let num_lines = buf.len_lines().max(1);
        let mut cache = LineGraphemeCache::new();
        let mut g_col = cache.get(buf, row).char_col_to_grapheme(cur_char_col);

        for _ in 0..count {
            let next = step_word_forward(buf, num_lines, row, g_col, &mut cache);
            if next == (row, g_col) {
                break;
            }
            (row, g_col) = next;
        }

        let char_col = cache.get(buf, row).grapheme_to_char_col(g_col, false);
        set_cursor_row_char_col(editor, row, char_col);
        self.curswant = Some(g_col);
    }

    fn move_word_back(&mut self, editor: &mut EditorState, count: usize) {
        let (mut row, cur_char_col) = cursor_row_char_col(editor);
        let buf = editor.active_buffer();
        let mut cache = LineGraphemeCache::new();
        let mut g_col = cache.get(buf, row).char_col_to_grapheme(cur_char_col);

        for _ in 0..count {
            let next = step_word_back(buf, row, g_col, &mut cache);
            if next == (row, g_col) {
                break;
            }
            (row, g_col) = next;
        }

        let char_col = cache.get(buf, row).grapheme_to_char_col(g_col, false);
        set_cursor_row_char_col(editor, row, char_col);
        self.curswant = Some(g_col);
    }

    fn move_word_end(&mut self, editor: &mut EditorState, count: usize) {
        let (mut row, cur_char_col) = cursor_row_char_col(editor);
        let buf = editor.active_buffer();
        let num_lines = buf.len_lines().max(1);
        let mut cache = LineGraphemeCache::new();
        let mut g_col = cache.get(buf, row).char_col_to_grapheme(cur_char_col);

        for _ in 0..count {
            let next = step_word_end(buf, num_lines, row, g_col, &mut cache);
            if next == (row, g_col) {
                break;
            }
            (row, g_col) = next;
        }

        let char_col = cache.get(buf, row).grapheme_to_char_col(g_col, false);
        set_cursor_row_char_col(editor, row, char_col);
        self.curswant = Some(g_col);
    }

    fn enter_insert(&mut self, pos: InsertPos, editor: &mut EditorState) -> Result<(), ModalError> {
        let (row, cur_char_col) = cursor_row_char_col(editor);
        let orig_cursor = editor.cursor();
        let gid = editor.next_active_undo_group_id();

        self.mode = Mode::Insert;
        self.insert_undo_group = Some(gid);
        self.pending_autoindent_row = None;
        self.status_message = None;
        self.curswant = None;

        match pos {
            InsertPos::Before => {
                let lg = LineGraphemes::for_line(editor.active_buffer(), row);
                let g_col = lg.char_col_to_grapheme(cur_char_col);
                let char_col = lg.grapheme_to_char_col(g_col, true);
                set_cursor_row_char_col(editor, row, char_col);
            }
            InsertPos::After => {
                let lg = LineGraphemes::for_line(editor.active_buffer(), row);
                let g_col = lg.char_col_to_grapheme(cur_char_col);
                let target_g = if lg.is_empty() {
                    0
                } else {
                    (g_col + 1).min(lg.len())
                };
                let char_col = lg.grapheme_to_char_col(target_g, true);
                set_cursor_row_char_col(editor, row, char_col);
            }
            InsertPos::LineStart => {
                let lg = LineGraphemes::for_line(editor.active_buffer(), row);
                let target_g = lg.first_non_blank_insert_grapheme();
                let char_col = lg.grapheme_to_char_col(target_g, true);
                set_cursor_row_char_col(editor, row, char_col);
            }
            InsertPos::LineEnd => {
                let lg = LineGraphemes::for_line(editor.active_buffer(), row);
                let char_col = lg.grapheme_to_char_col(lg.len(), true);
                set_cursor_row_char_col(editor, row, char_col);
            }
            InsertPos::NewLineBelow => {
                let buf = editor.active_buffer();
                let indent = leading_indent_string(buf, row);
                let line_start_char = buf.rope().line_to_char(row);
                let content_chars = line_content_char_len(buf, row);
                let ins_char = line_start_char + content_chars;
                let ins_byte = buf.rope().char_to_byte(ins_char);
                let insertion = format!("\n{indent}");
                let new_cursor = CharIdx(ins_char + 1 + indent.chars().count());
                let cs = ChangeSet::single(
                    Edit::new(ByteIdx(ins_byte), ByteIdx(ins_byte), insertion),
                    buf.rope(),
                )?;
                let tx = Transaction::new(
                    cs,
                    Some(orig_cursor),
                    Some(new_cursor),
                    Some(gid),
                    TxOrigin::InsertGroup,
                );
                editor.commit_active(tx)?;
                if !indent.is_empty() {
                    self.pending_autoindent_row = Some(row + 1);
                }
            }
            InsertPos::NewLineAbove => {
                let buf = editor.active_buffer();
                let indent = leading_indent_string(buf, row);
                let ins_char = buf.rope().line_to_char(row);
                let ins_byte = buf.rope().char_to_byte(ins_char);
                let insertion = format!("{indent}\n");
                let new_cursor = CharIdx(ins_char + indent.chars().count());
                let cs = ChangeSet::single(
                    Edit::new(ByteIdx(ins_byte), ByteIdx(ins_byte), insertion),
                    buf.rope(),
                )?;
                let tx = Transaction::new(
                    cs,
                    Some(orig_cursor),
                    Some(new_cursor),
                    Some(gid),
                    TxOrigin::InsertGroup,
                );
                editor.commit_active(tx)?;
                if !indent.is_empty() {
                    self.pending_autoindent_row = Some(row);
                }
            }
        }

        Ok(())
    }

    fn exit_insert(&mut self, editor: &mut EditorState) -> Result<(), ModalError> {
        let ai_row = self.pending_autoindent_row.take();
        let gid = self.insert_undo_group.take();
        self.mode = Mode::Normal;

        if let Some(target_row) = ai_row {
            let (cur_row, _) = cursor_row_char_col(editor);
            if cur_row == target_row {
                let buf = editor.active_buffer();
                let content_chars = line_content_char_len(buf, cur_row);
                if content_chars > 0 && is_line_all_vim_blank(buf, cur_row) {
                    let line_start_char = buf.rope().line_to_char(cur_row);
                    let start_byte = buf.rope().char_to_byte(line_start_char);
                    let end_byte = buf.rope().char_to_byte(line_start_char + content_chars);
                    let cur = editor.cursor();
                    let cs = ChangeSet::single(
                        Edit::new(ByteIdx(start_byte), ByteIdx(end_byte), ""),
                        buf.rope(),
                    )?;
                    let tx = Transaction::new(
                        cs,
                        Some(cur),
                        Some(CharIdx(line_start_char)),
                        gid,
                        TxOrigin::InsertGroup,
                    );
                    editor.commit_active(tx)?;
                }
            }
        }

        let (row, cur_char_col) = cursor_row_char_col(editor);
        let lg = LineGraphemes::for_line(editor.active_buffer(), row);
        let g_col = lg.char_col_to_grapheme(cur_char_col);
        let new_g = g_col.saturating_sub(1).min(lg.max_normal_grapheme());
        let new_char_col = lg.grapheme_to_char_col(new_g, false);
        set_cursor_row_char_col(editor, row, new_char_col);
        self.curswant = Some(new_g);
        Ok(())
    }

    fn ensure_insert_undo_group(&mut self, editor: &mut EditorState) -> UndoGroupId {
        if let Some(gid) = self.insert_undo_group {
            gid
        } else {
            let gid = editor.next_active_undo_group_id();
            self.insert_undo_group = Some(gid);
            gid
        }
    }

    fn insert_text(&mut self, text: &str, editor: &mut EditorState) -> Result<(), ModalError> {
        let gid = self.ensure_insert_undo_group(editor);
        if !text.is_empty() {
            self.pending_autoindent_row = None;
        }
        let cursor = editor.cursor();
        let rope = editor.active_buffer().rope();
        let clamped = cursor.0.min(rope.len_chars());
        let byte_pos = rope.char_to_byte(clamped);
        let inserted_chars = text.chars().count();
        let new_cursor = CharIdx(clamped + inserted_chars);

        let cs = ChangeSet::single(Edit::new(ByteIdx(byte_pos), ByteIdx(byte_pos), text), rope)?;
        let tx = Transaction::new(
            cs,
            Some(CharIdx(clamped)),
            Some(new_cursor),
            Some(gid),
            TxOrigin::InsertGroup,
        );
        editor.commit_active(tx)?;
        self.curswant = None;
        Ok(())
    }

    fn insert_backspace(&mut self, editor: &mut EditorState) -> Result<(), ModalError> {
        let clamped = editor.cursor().0.min(editor.active_buffer().len_chars());
        if clamped == 0 {
            self.pending_autoindent_row = None;
            return Ok(());
        }
        let gid = self.ensure_insert_undo_group(editor);
        let (row, cur_char_col) = cursor_row_char_col(editor);

        let (start_byte, end_byte, new_cursor_char, clears_ai) = {
            let buf = editor.active_buffer();
            let rope = buf.rope();
            if cur_char_col == 0 {
                // Join with previous line by deleting its trailing newline (`\n` or `\r\n`).
                let prev_row = row - 1;
                let prev_start_char = rope.line_to_char(prev_row);
                let prev_content_chars = line_content_char_len(buf, prev_row);
                let nl_start_char = prev_start_char + prev_content_chars;
                (
                    rope.char_to_byte(nl_start_char),
                    rope.char_to_byte(clamped),
                    nl_start_char,
                    true,
                )
            } else {
                let lg = LineGraphemes::for_line(buf, row);
                let line_start_char = rope.line_to_char(row);
                let line_start_byte = rope.line_to_byte(row);
                let g_idx = lg.char_col_to_grapheme(cur_char_col);
                let (del_start_b, del_end_b, target_char_col) =
                    if g_idx < lg.len() && cur_char_col > lg.grapheme_char_start(g_idx) {
                        // Cursor was mid-grapheme: delete the whole cluster containing it.
                        let (bs, be) = lg.grapheme_byte_range(g_idx);
                        (bs, be, lg.grapheme_char_start(g_idx))
                    } else if g_idx > 0 {
                        let (bs, be) = lg.grapheme_byte_range(g_idx - 1);
                        (bs, be, lg.grapheme_char_start(g_idx - 1))
                    } else {
                        (0, 0, 0)
                    };
                (
                    line_start_byte + del_start_b,
                    line_start_byte + del_end_b,
                    line_start_char + target_char_col,
                    target_char_col == 0,
                )
            }
        };

        if clears_ai || self.pending_autoindent_row != Some(row) {
            self.pending_autoindent_row = None;
        }

        if start_byte == end_byte {
            return Ok(());
        }

        let rope = editor.active_buffer().rope();
        let cs = ChangeSet::single(Edit::new(ByteIdx(start_byte), ByteIdx(end_byte), ""), rope)?;
        let tx = Transaction::new(
            cs,
            Some(CharIdx(clamped)),
            Some(CharIdx(new_cursor_char)),
            Some(gid),
            TxOrigin::InsertGroup,
        );
        editor.commit_active(tx)?;
        self.curswant = None;
        Ok(())
    }

    fn insert_newline(&mut self, editor: &mut EditorState) -> Result<(), ModalError> {
        let gid = self.ensure_insert_undo_group(editor);
        let (row, col) = cursor_row_char_col(editor);
        let strip_prev_ai = self.pending_autoindent_row == Some(row)
            && is_line_all_vim_blank(editor.active_buffer(), row);

        let buf = editor.active_buffer();
        let rope = buf.rope();
        let line_start_char = rope.line_to_char(row);
        let content_len = line_content_char_len(buf, row);
        let clamped_col = col.min(content_len);
        let cursor_char = line_start_char + clamped_col;
        let cursor_byte = rope.char_to_byte(cursor_char);

        let indent = leading_indent_string(buf, row);
        let indent_chars = indent.chars().count();

        let (start_byte, end_byte, replacement, new_cursor_char, next_ai_row) = if strip_prev_ai {
            let line_start_byte = rope.line_to_byte(row);
            let line_end_byte = rope.char_to_byte(line_start_char + content_len);
            let rep = format!("\n{indent}");
            let new_cur = line_start_char + 1 + indent_chars;
            let ai_next = if indent.is_empty() {
                None
            } else {
                Some(row + 1)
            };
            (line_start_byte, line_end_byte, rep, new_cur, ai_next)
        } else if clamped_col >= indent_chars {
            let rep = format!("\n{indent}");
            let has_trailing_non_blank = !rope
                .line(row)
                .chars()
                .take(content_len)
                .skip(clamped_col)
                .all(is_vim_blank);
            let ai_next = if indent.is_empty() || has_trailing_non_blank {
                None
            } else {
                Some(row + 1)
            };
            (
                cursor_byte,
                cursor_byte,
                rep,
                cursor_char + 1 + indent_chars,
                ai_next,
            )
        } else {
            // Cursor sits inside leading indentation: preserve prefix before cursor
            // and strip the remaining leading whitespace after the cursor (Vim autoindent).
            let prefix: String = indent.chars().take(clamped_col).collect();
            let end_char = line_start_char + indent_chars;
            let end_b = rope.char_to_byte(end_char);
            let rep = format!("\n{prefix}");
            let has_trailing_non_blank = !rope
                .line(row)
                .chars()
                .take(content_len)
                .skip(indent_chars)
                .all(is_vim_blank);
            let ai_next = if prefix.is_empty() || has_trailing_non_blank {
                None
            } else {
                Some(row + 1)
            };
            (
                cursor_byte,
                end_b,
                rep,
                cursor_char + 1 + clamped_col,
                ai_next,
            )
        };

        let cs = ChangeSet::single(
            Edit::new(ByteIdx(start_byte), ByteIdx(end_byte), replacement),
            rope,
        )?;
        let tx = Transaction::new(
            cs,
            Some(CharIdx(cursor_char)),
            Some(CharIdx(new_cursor_char)),
            Some(gid),
            TxOrigin::InsertGroup,
        );
        editor.commit_active(tx)?;
        self.pending_autoindent_row = next_ai_row;
        self.curswant = None;
        Ok(())
    }

    fn delete_chars_under_cursor(
        &mut self,
        editor: &mut EditorState,
        count: usize,
    ) -> Result<(), ModalError> {
        let (row, cur_char_col) = cursor_row_char_col(editor);
        let buf = editor.active_buffer();
        let lg = LineGraphemes::for_line(buf, row);
        if lg.is_empty() {
            return Ok(());
        }

        let g_col = lg.char_col_to_grapheme(cur_char_col);
        if g_col >= lg.len() {
            return Ok(());
        }

        let del_count = count.min(lg.len() - g_col);
        let rope = buf.rope();
        let line_start_byte = rope.line_to_byte(row);
        let line_start_char = rope.line_to_char(row);

        let (start_b, _) = lg.grapheme_byte_range(g_col);
        let (_, end_b) = lg.grapheme_byte_range(g_col + del_count - 1);
        let start_byte = line_start_byte + start_b;
        let end_byte = line_start_byte + end_b;
        let start_char = line_start_char + lg.grapheme_char_start(g_col);

        let remaining = lg.len() - del_count;
        let new_g = if remaining == 0 {
            0
        } else {
            g_col.min(remaining - 1)
        };
        let new_char_col = if remaining == 0 {
            0
        } else if new_g < g_col {
            lg.grapheme_char_start(new_g)
        } else {
            lg.grapheme_char_start(g_col)
        };
        let new_cursor = CharIdx(line_start_char + new_char_col);

        let cs = ChangeSet::single(Edit::new(ByteIdx(start_byte), ByteIdx(end_byte), ""), rope)?;
        let tx = Transaction::new(
            cs,
            Some(CharIdx(start_char)),
            Some(new_cursor),
            None,
            TxOrigin::User,
        );
        editor.commit_active(tx)?;
        self.curswant = Some(new_g);
        Ok(())
    }
}

fn register_default_bindings(registry: &mut KeymapRegistry) {
    let normal = KeyScope::Global(Mode::Normal);
    let defaults = [
        (
            "<Esc>",
            Action::ClearSearchHighlight,
            "Clear search highlight",
        ),
        ("<leader>uw", Action::ToggleWrap, "Toggle line wrap"),
        (
            "<C-Left>",
            Action::FocusWindow(Direction::Left),
            "Focus left window",
        ),
        (
            "<C-Down>",
            Action::FocusWindow(Direction::Down),
            "Focus lower window",
        ),
        (
            "<C-Up>",
            Action::FocusWindow(Direction::Up),
            "Focus upper window",
        ),
        (
            "<C-Right>",
            Action::FocusWindow(Direction::Right),
            "Focus right window",
        ),
        ("<C-z>", Action::Suspend, "Suspend editor"),
    ];

    for (notation, action, desc) in defaults {
        registry
            .bind_notation(normal.clone(), notation, action, desc)
            .expect("built-in default key notation must be valid");
    }
}

fn count_digit_for(key: KeyPress, has_pending_count: bool) -> Option<usize> {
    if !key.modifiers.is_empty() {
        return None;
    }
    match key.code {
        KeyCode::Char(ch @ '1'..='9') => Some((ch as usize) - ('0' as usize)),
        KeyCode::Char('0') if has_pending_count => Some(0),
        _ => None,
    }
}

const fn is_builtin_normal_prefix(key: KeyPress) -> bool {
    key.modifiers.is_empty() && matches!(key.code, KeyCode::Char('g'))
}

fn builtin_normal_single_key(key: KeyPress, count: Option<usize>) -> Option<Action> {
    if !key.modifiers.is_empty() {
        return None;
    }
    let n = count.unwrap_or(1).max(1);
    match key.code {
        KeyCode::Char('h') | KeyCode::Left => Some(Action::MoveLeft(n)),
        KeyCode::Char('j') | KeyCode::Down => Some(Action::MoveDown(n)),
        KeyCode::Char('k') | KeyCode::Up => Some(Action::MoveUp(n)),
        KeyCode::Char('l') | KeyCode::Right => Some(Action::MoveRight(n)),
        KeyCode::Char('w') => Some(Action::WordForward(n)),
        KeyCode::Char('b') => Some(Action::WordBack(n)),
        KeyCode::Char('e') => Some(Action::WordEnd(n)),
        KeyCode::Char('0') | KeyCode::Home => Some(Action::LineStart),
        KeyCode::Char('^') => Some(Action::FirstNonBlank),
        KeyCode::Char('$') | KeyCode::End => Some(Action::LineEnd(n)),
        KeyCode::Char('G') => Some(Action::BufferEnd(count)),
        KeyCode::Char('i') => Some(Action::EnterInsert(InsertPos::Before)),
        KeyCode::Char('a') => Some(Action::EnterInsert(InsertPos::After)),
        KeyCode::Char('I') => Some(Action::EnterInsert(InsertPos::LineStart)),
        KeyCode::Char('A') => Some(Action::EnterInsert(InsertPos::LineEnd)),
        KeyCode::Char('o') => Some(Action::EnterInsert(InsertPos::NewLineBelow)),
        KeyCode::Char('O') => Some(Action::EnterInsert(InsertPos::NewLineAbove)),
        KeyCode::Char('x') => Some(Action::DeleteCharUnderCursor(n)),
        KeyCode::Char(':') => Some(Action::EnterCommand),
        _ => None,
    }
}

fn builtin_insert_single_key(key: KeyPress) -> Option<Action> {
    match key.code {
        KeyCode::Esc => Some(Action::ExitInsert),
        KeyCode::Char('[') if key.modifiers == KeyModifiers::CTRL => Some(Action::ExitInsert),
        KeyCode::Backspace if !key.modifiers.ctrl && !key.modifiers.alt => Some(Action::Backspace),
        KeyCode::Enter if !key.modifiers.ctrl && !key.modifiers.alt => Some(Action::Newline),
        KeyCode::Tab if !key.modifiers.ctrl && !key.modifiers.alt => Some(Action::InsertChar('\t')),
        KeyCode::Left if key.modifiers.is_empty() => Some(Action::MoveLeft(1)),
        KeyCode::Down if key.modifiers.is_empty() => Some(Action::MoveDown(1)),
        KeyCode::Up if key.modifiers.is_empty() => Some(Action::MoveUp(1)),
        KeyCode::Right if key.modifiers.is_empty() => Some(Action::MoveRight(1)),
        KeyCode::Char(ch) if !key.modifiers.ctrl && !key.modifiers.alt && !ch.is_control() => {
            Some(Action::InsertChar(ch))
        }
        _ => None,
    }
}

fn builtin_command_single_key(key: KeyPress) -> Option<Action> {
    match key.code {
        KeyCode::Esc => Some(Action::CancelCommand),
        KeyCode::Char('c') if key.modifiers == KeyModifiers::CTRL => Some(Action::CancelCommand),
        KeyCode::Enter if !key.modifiers.ctrl && !key.modifiers.alt => Some(Action::SubmitCommand),
        KeyCode::Backspace if !key.modifiers.ctrl && !key.modifiers.alt => {
            Some(Action::CommandBackspace)
        }
        KeyCode::Char(ch) if !key.modifiers.ctrl && !key.modifiers.alt && !ch.is_control() => {
            Some(Action::CommandInput(ch))
        }
        _ => None,
    }
}

fn apply_count_to_action(action: Action, count: Option<usize>) -> Action {
    let Some(c) = count else {
        return action;
    };
    let n = c.max(1);
    match action {
        Action::MoveLeft(_) => Action::MoveLeft(n),
        Action::MoveDown(_) => Action::MoveDown(n),
        Action::MoveUp(_) => Action::MoveUp(n),
        Action::MoveRight(_) => Action::MoveRight(n),
        Action::WordForward(_) => Action::WordForward(n),
        Action::WordBack(_) => Action::WordBack(n),
        Action::WordEnd(_) => Action::WordEnd(n),
        Action::LineEnd(_) => Action::LineEnd(n),
        Action::BufferStart(None) => Action::BufferStart(Some(c)),
        Action::BufferEnd(None) => Action::BufferEnd(Some(c)),
        Action::DeleteCharUnderCursor(_) => Action::DeleteCharUnderCursor(n),
        other => other,
    }
}

fn longest_exact_prefix(
    registry: &KeymapRegistry,
    scopes: &[KeyScope],
    seq: &[KeyPress],
) -> Option<(usize, Action)> {
    for len in (1..=seq.len()).rev() {
        if let Some(action) = registry.resolve_exact(scopes, &seq[..len]) {
            return Some((len, action));
        }
    }
    None
}

fn cursor_row_char_col(editor: &EditorState) -> (usize, usize) {
    let rope = editor.active_buffer().rope();
    let clamped = editor.cursor().0.min(rope.len_chars());
    let row = rope.char_to_line(clamped);
    let line_start_char = rope.line_to_char(row);
    (row, clamped.saturating_sub(line_start_char))
}

fn set_cursor_row_char_col(editor: &mut EditorState, row: usize, char_col: usize) {
    let char_idx = {
        let buf = editor.active_buffer();
        let last_row = buf.len_lines().max(1) - 1;
        let clamped_row = row.min(last_row);
        let max_chars = line_content_char_len(buf, clamped_row);
        let clamped_col = char_col.min(max_chars);
        buf.rope().line_to_char(clamped_row) + clamped_col
    };
    editor.set_cursor(CharIdx(char_idx));
}

fn line_content_char_len(buf: &Buffer, row: usize) -> usize {
    let rope = buf.rope();
    if row >= rope.len_lines() {
        return 0;
    }
    let slice = rope.line(row);
    let mut len = slice.len_chars();
    if len > 0 && slice.char(len - 1) == '\n' {
        len -= 1;
    }
    if len > 0 && slice.char(len - 1) == '\r' {
        len -= 1;
    }
    len
}

fn is_line_all_vim_blank(buf: &Buffer, row: usize) -> bool {
    let len = line_content_char_len(buf, row);
    buf.rope().line(row).chars().take(len).all(is_vim_blank)
}

fn leading_indent_string(buf: &Buffer, row: usize) -> String {
    let len = line_content_char_len(buf, row);
    if len == 0 {
        return String::new();
    }
    buf.rope()
        .line(row)
        .chars()
        .take(len)
        .take_while(|&ch| ch == ' ' || ch == '\t')
        .collect()
}

fn normalize_paste_newlines(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\r' {
            if chars.peek() == Some(&'\n') {
                let _ = chars.next();
            }
            out.push('\n');
        } else {
            out.push(ch);
        }
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CharClass {
    Whitespace,
    Keyword,
    Punctuation,
}

const fn is_vim_blank(ch: char) -> bool {
    ch == ' ' || ch == '\t'
}

fn char_class(ch: char) -> CharClass {
    if ch.is_whitespace() {
        CharClass::Whitespace
    } else if ch.is_alphanumeric() || ch == '_' {
        CharClass::Keyword
    } else {
        CharClass::Punctuation
    }
}

#[derive(Clone, Copy, Debug)]
struct GraphemeSpan {
    byte_start: usize,
    byte_end: usize,
    char_start: usize,
    char_end: usize,
    class: CharClass,
    is_blank: bool,
}

#[derive(Clone, Debug, Default)]
struct LineGraphemes {
    spans: Vec<GraphemeSpan>,
    total_chars: usize,
}

impl LineGraphemes {
    fn for_line(buf: &Buffer, row: usize) -> Self {
        let mut out = Self::default();
        out.populate_from(buf, row);
        out
    }

    fn populate_from(&mut self, buf: &Buffer, row: usize) {
        self.spans.clear();
        self.total_chars = 0;

        let content_chars = line_content_char_len(buf, row);
        if content_chars == 0 || row >= buf.len_lines() {
            return;
        }

        let mut line = String::with_capacity(content_chars);
        line.extend(buf.rope().line(row).chars().take(content_chars));

        let mut char_acc = 0usize;
        for (byte_start, g) in line.grapheme_indices(true) {
            let g_chars = g.chars().count();
            let first = g.chars().next().unwrap_or(' ');
            let byte_end = byte_start + g.len();
            let char_start = char_acc;
            let char_end = char_acc + g_chars;
            self.spans.push(GraphemeSpan {
                byte_start,
                byte_end,
                char_start,
                char_end,
                class: char_class(first),
                is_blank: g_chars == 1 && is_vim_blank(first),
            });
            char_acc = char_end;
        }
        self.total_chars = char_acc;
    }

    fn len(&self) -> usize {
        self.spans.len()
    }

    fn is_empty(&self) -> bool {
        self.spans.is_empty()
    }

    fn max_normal_grapheme(&self) -> usize {
        self.spans.len().saturating_sub(1)
    }

    fn class_at(&self, g_idx: usize) -> CharClass {
        self.spans[g_idx].class
    }

    fn grapheme_byte_range(&self, g_idx: usize) -> (usize, usize) {
        let span = self.spans[g_idx];
        (span.byte_start, span.byte_end)
    }

    fn grapheme_char_start(&self, g_idx: usize) -> usize {
        self.spans[g_idx].char_start
    }

    fn char_col_to_grapheme(&self, char_col: usize) -> usize {
        if char_col >= self.total_chars {
            return self.spans.len();
        }
        for (idx, span) in self.spans.iter().enumerate() {
            if char_col < span.char_end {
                return idx;
            }
        }
        self.spans.len()
    }

    fn grapheme_to_char_col(&self, g_idx: usize, allow_eol: bool) -> usize {
        if self.spans.is_empty() {
            return 0;
        }
        if allow_eol && g_idx >= self.spans.len() {
            return self.total_chars;
        }
        let clamped = g_idx.min(self.spans.len() - 1);
        self.spans[clamped].char_start
    }

    fn first_non_blank_normal_grapheme(&self) -> usize {
        if self.spans.is_empty() {
            return 0;
        }
        for (idx, span) in self.spans.iter().enumerate() {
            if !span.is_blank {
                return idx;
            }
        }
        self.spans.len() - 1
    }

    fn first_non_blank_insert_grapheme(&self) -> usize {
        for (idx, span) in self.spans.iter().enumerate() {
            if !span.is_blank {
                return idx;
            }
        }
        self.spans.len()
    }
}

struct LineGraphemeCache {
    cached_row: Option<usize>,
    line: LineGraphemes,
}

impl LineGraphemeCache {
    fn new() -> Self {
        Self {
            cached_row: None,
            line: LineGraphemes::default(),
        }
    }

    fn get(&mut self, buf: &Buffer, row: usize) -> &LineGraphemes {
        if self.cached_row != Some(row) {
            self.line.populate_from(buf, row);
            self.cached_row = Some(row);
        }
        &self.line
    }
}

fn step_word_forward(
    buf: &Buffer,
    num_lines: usize,
    row: usize,
    g_col: usize,
    cache: &mut LineGraphemeCache,
) -> (usize, usize) {
    let line = cache.get(buf, row);
    let len = line.len();

    if len == 0 {
        if row + 1 >= num_lines {
            return (row, 0);
        }
        return advance_to_next_line_word(buf, num_lines, row + 1, cache);
    }

    let mut g = g_col.min(len - 1);
    let c0 = line.class_at(g);
    if c0 != CharClass::Whitespace {
        while g < len && line.class_at(g) == c0 {
            g += 1;
        }
    }
    while g < len && line.class_at(g) == CharClass::Whitespace {
        g += 1;
    }

    if g < len {
        return (row, g);
    }

    if row + 1 >= num_lines {
        return (row, len - 1);
    }

    advance_to_next_line_word(buf, num_lines, row + 1, cache)
}

fn advance_to_next_line_word(
    buf: &Buffer,
    num_lines: usize,
    mut r: usize,
    cache: &mut LineGraphemeCache,
) -> (usize, usize) {
    loop {
        let line = cache.get(buf, r);
        let len = line.len();
        if len == 0 {
            return (r, 0);
        }
        let mut g = 0usize;
        while g < len && line.class_at(g) == CharClass::Whitespace {
            g += 1;
        }
        if g < len {
            return (r, g);
        }
        if r + 1 >= num_lines {
            return (r, len - 1);
        }
        r += 1;
    }
}

fn step_word_back(
    buf: &Buffer,
    row: usize,
    g_col: usize,
    cache: &mut LineGraphemeCache,
) -> (usize, usize) {
    let mut r = row;
    let line_len = cache.get(buf, r).len();
    let mut g = g_col.min(line_len.saturating_sub(1));

    // Step one grapheme backward, crossing to the previous line if at col 0.
    if g > 0 {
        g -= 1;
    } else {
        if r == 0 {
            return (0, 0);
        }
        r -= 1;
        let prev_len = cache.get(buf, r).len();
        if prev_len == 0 {
            return (r, 0);
        }
        g = prev_len - 1;
    }

    // Skip whitespace backward across lines, stopping on an empty line or BOF.
    loop {
        let line = cache.get(buf, r);
        while g > 0 && line.class_at(g) == CharClass::Whitespace {
            g -= 1;
        }
        if line.class_at(g) != CharClass::Whitespace {
            break;
        }
        if r == 0 {
            return (0, 0);
        }
        r -= 1;
        let prev_len = cache.get(buf, r).len();
        if prev_len == 0 {
            return (r, 0);
        }
        g = prev_len - 1;
    }

    // Move to the start of the contiguous non-whitespace token.
    let line = cache.get(buf, r);
    let c0 = line.class_at(g);
    while g > 0 && line.class_at(g - 1) == c0 {
        g -= 1;
    }
    (r, g)
}

fn step_word_end(
    buf: &Buffer,
    num_lines: usize,
    row: usize,
    g_col: usize,
    cache: &mut LineGraphemeCache,
) -> (usize, usize) {
    let mut r = row;
    let first_len = cache.get(buf, r).len();
    let mut g = g_col.min(first_len.saturating_sub(1));

    // Step one grapheme forward, crossing to the next line if at end of line.
    if first_len == 0 || g + 1 >= first_len {
        if r + 1 >= num_lines {
            return (r, first_len.saturating_sub(1));
        }
        r += 1;
        g = 0;
    } else {
        g += 1;
    }

    // Skip whitespace (and empty lines) forward until a non-whitespace grapheme or EOF.
    loop {
        let line = cache.get(buf, r);
        let len = line.len();
        while g < len && line.class_at(g) == CharClass::Whitespace {
            g += 1;
        }
        if g < len {
            break;
        }
        if r + 1 >= num_lines {
            return (r, len.saturating_sub(1));
        }
        r += 1;
        g = 0;
    }

    // Advance to the last grapheme of the contiguous token.
    let line = cache.get(buf, r);
    let len = line.len();
    let c0 = line.class_at(g);
    while g + 1 < len && line.class_at(g + 1) == c0 {
        g += 1;
    }
    (r, g)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

    use ruvi_core::coords::BufferRow;

    use super::*;

    struct TestDir(PathBuf);

    impl TestDir {
        fn new() -> Self {
            static COUNTER: AtomicU64 = AtomicU64::new(1);
            let n = COUNTER.fetch_add(1, Ordering::Relaxed);
            let path =
                std::env::temp_dir().join(format!("ruvi_modal_test_{}_{}", std::process::id(), n));
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn ctx() -> ScopeContext {
        ScopeContext::new(BufferId(1))
    }

    fn editor_with(text: &str) -> EditorState {
        let mut ed = EditorState::new();
        ed.open_text(text, None);
        ed
    }

    fn press_seq(engine: &mut ModalEngine, editor: &mut EditorState, notation: &str) {
        let seq = KeySequence::parse(notation).unwrap();
        let c = ctx();
        for &kp in seq.as_slice() {
            let actions = engine.handle_key(kp, &c);
            for a in actions {
                let _ = engine.execute_action(a, editor);
            }
        }
    }

    #[test]
    fn default_bindings_and_layered_scope_precedence() {
        let mut engine = ModalEngine::new();
        let mut editor = editor_with("hello");
        let base_ctx = ScopeContext::new(BufferId(1)).with_filetype("rust");

        // <leader>uw resolves to ToggleWrap
        let actions = press_notation_collect(&mut engine, "<leader>uw", &base_ctx);
        assert_eq!(actions, vec![Action::ToggleWrap]);
        assert!(engine.pending_timeout().is_none());

        // <C-Left/Down/Up/Right> and <C-z> and <Esc>
        assert_eq!(
            press_notation_collect(&mut engine, "<C-Left>", &base_ctx),
            vec![Action::FocusWindow(Direction::Left)]
        );
        assert_eq!(
            press_notation_collect(&mut engine, "<C-Down>", &base_ctx),
            vec![Action::FocusWindow(Direction::Down)]
        );
        assert_eq!(
            press_notation_collect(&mut engine, "<C-Up>", &base_ctx),
            vec![Action::FocusWindow(Direction::Up)]
        );
        assert_eq!(
            press_notation_collect(&mut engine, "<C-Right>", &base_ctx),
            vec![Action::FocusWindow(Direction::Right)]
        );
        assert_eq!(
            press_notation_collect(&mut engine, "<C-z>", &base_ctx),
            vec![Action::Suspend]
        );
        assert_eq!(
            press_notation_collect(&mut engine, "<Esc>", &base_ctx),
            vec![Action::ClearSearchHighlight]
        );

        // Layered scope precedence: Popup > Buffer > ModeFiletype > Global
        let ft_action = Action::Custom(CommandId::new("ft"));
        let buf_action = Action::Custom(CommandId::new("buf"));
        let pop_action = Action::Custom(CommandId::new("pop"));

        engine
            .registry_mut()
            .bind_notation(
                KeyScope::ModeFiletype {
                    mode: Mode::Normal,
                    filetype: "rust".into(),
                },
                "<leader>k",
                ft_action.clone(),
                "filetype",
            )
            .unwrap();
        assert_eq!(
            press_notation_collect(&mut engine, "<leader>k", &base_ctx),
            vec![ft_action]
        );

        engine
            .registry_mut()
            .bind_notation(
                KeyScope::Buffer(BufferId(1)),
                "<leader>k",
                buf_action.clone(),
                "buffer",
            )
            .unwrap();
        assert_eq!(
            press_notation_collect(&mut engine, "<leader>k", &base_ctx),
            vec![buf_action]
        );

        let pop_ctx = base_ctx.with_popup(ruvi_core::editor::FloatId(9));
        engine
            .registry_mut()
            .bind_notation(
                KeyScope::Popup(ruvi_core::editor::FloatId(9)),
                "<leader>k",
                pop_action.clone(),
                "popup",
            )
            .unwrap();
        assert_eq!(
            press_notation_collect(&mut engine, "<leader>k", &pop_ctx),
            vec![pop_action]
        );

        // Execute ToggleWrap updates EditorState
        let out = engine
            .execute_action(Action::ToggleWrap, &mut editor)
            .unwrap();
        assert_eq!(out, DispatchOutcome::ToggleWrap(false));
        assert!(!editor.active_window().options.wrap);
    }

    fn press_notation_collect(
        engine: &mut ModalEngine,
        notation: &str,
        ctx: &ScopeContext,
    ) -> Vec<Action> {
        let seq = KeySequence::parse(notation).unwrap();
        let mut out = Vec::new();
        for &kp in seq.as_slice() {
            out.extend(engine.handle_key(kp, ctx));
        }
        out
    }

    #[test]
    fn timeout_disarms_when_idle_and_flushes_exact_prefix() {
        let mut engine = ModalEngine::new();
        let c = ctx();
        assert!(engine.pending_timeout().is_none());

        // Bind both `a` and `ab` in Normal mode to verify pending + timeout flush.
        engine
            .registry_mut()
            .bind_notation(
                KeyScope::Global(Mode::Normal),
                "za",
                Action::Custom(CommandId::new("short")),
                "short",
            )
            .unwrap();
        engine
            .registry_mut()
            .bind_notation(
                KeyScope::Global(Mode::Normal),
                "zab",
                Action::Custom(CommandId::new("long")),
                "long",
            )
            .unwrap();

        assert!(engine.handle_key(KeyPress::char('z'), &c).is_empty());
        assert!(engine.pending_timeout().is_some());
        assert!(engine.handle_key(KeyPress::char('a'), &c).is_empty());
        assert!(engine.pending_timeout().is_some());

        // Timeout flushes exact match `za` and disarms timer.
        let flushed = engine.on_timeout();
        assert_eq!(flushed, vec![Action::Custom(CommandId::new("short"))]);
        assert!(engine.pending_timeout().is_none());

        // Unmatched continuation after `za` flushes `za` and dispatches trailing key `l`.
        assert!(engine.handle_key(KeyPress::char('z'), &c).is_empty());
        assert!(engine.handle_key(KeyPress::char('a'), &c).is_empty());
        let actions = engine.handle_key(KeyPress::char('l'), &c);
        assert_eq!(
            actions,
            vec![
                Action::Custom(CommandId::new("short")),
                Action::MoveRight(1),
            ]
        );
        assert!(engine.pending_timeout().is_none());
    }

    #[test]
    fn zero_without_count_is_line_start_and_with_count_extends_count() {
        let mut engine = ModalEngine::new();
        let mut editor = editor_with("0123456789012345");

        press_seq(&mut engine, &mut editor, "10l");
        assert_eq!(editor.cursor(), CharIdx(10));

        press_seq(&mut engine, &mut editor, "0");
        assert_eq!(editor.cursor(), CharIdx(0));

        press_seq(&mut engine, &mut editor, "12l");
        assert_eq!(editor.cursor(), CharIdx(12));
    }

    #[test]
    fn motions_match_neovim_curswant_sol_and_clamping() {
        let mut engine = ModalEngine::new();
        let mut editor = editor_with("abcdef\nx\n12345678");

        // curswant across short line with j/k
        press_seq(&mut engine, &mut editor, "4l");
        assert_eq!(editor.cursor_row_byte_col(), (BufferRow(0), 4));
        press_seq(&mut engine, &mut editor, "j");
        assert_eq!(editor.cursor_row_byte_col(), (BufferRow(1), 0));
        press_seq(&mut engine, &mut editor, "j");
        assert_eq!(editor.cursor_row_byte_col(), (BufferRow(2), 4));

        // $ sets curswant = MAX across j/k, and [count]$ moves down count-1 lines
        press_seq(&mut engine, &mut editor, "gg0$");
        assert_eq!(editor.cursor_row_byte_col(), (BufferRow(0), 5));
        press_seq(&mut engine, &mut editor, "j");
        assert_eq!(editor.cursor_row_byte_col(), (BufferRow(1), 0));
        press_seq(&mut engine, &mut editor, "j");
        assert_eq!(editor.cursor_row_byte_col(), (BufferRow(2), 7));

        press_seq(&mut engine, &mut editor, "gg02$");
        assert_eq!(editor.cursor_row_byte_col(), (BufferRow(1), 0));
        press_seq(&mut engine, &mut editor, "gg03$");
        assert_eq!(editor.cursor_row_byte_col(), (BufferRow(2), 7));

        // gg / [count]gg / G / [count]G preserve curswant (startofline = false)
        let mut ed2 = editor_with("  bcdef\na\n  xyz123");
        press_seq(&mut engine, &mut ed2, "5ljgg");
        assert_eq!(ed2.cursor_row_byte_col(), (BufferRow(0), 5));
        press_seq(&mut engine, &mut ed2, "G");
        assert_eq!(ed2.cursor_row_byte_col(), (BufferRow(2), 5));
        press_seq(&mut engine, &mut ed2, "2gg");
        assert_eq!(ed2.cursor_row_byte_col(), (BufferRow(1), 0));
        press_seq(&mut engine, &mut ed2, "99G");
        assert_eq!(ed2.cursor_row_byte_col(), (BufferRow(2), 5));

        // ^ on whitespace-only line moves to last char
        let mut ed3 = editor_with("   ");
        press_seq(&mut engine, &mut ed3, "^");
        assert_eq!(ed3.cursor_row_byte_col(), (BufferRow(0), 2));
    }

    #[test]
    fn word_motions_w_b_e_match_neovim() {
        let mut engine = ModalEngine::new();

        // Punctuation + keyword + whitespace
        let mut ed = editor_with("foo.bar_baz + qux");
        press_seq(&mut engine, &mut ed, "w");
        assert_eq!(ed.cursor_row_byte_col(), (BufferRow(0), 3)); // '.'
        press_seq(&mut engine, &mut ed, "w");
        assert_eq!(ed.cursor_row_byte_col(), (BufferRow(0), 4)); // 'b'
        press_seq(&mut engine, &mut ed, "w");
        assert_eq!(ed.cursor_row_byte_col(), (BufferRow(0), 12)); // '+'
        press_seq(&mut engine, &mut ed, "w");
        assert_eq!(ed.cursor_row_byte_col(), (BufferRow(0), 14)); // 'q'
        press_seq(&mut engine, &mut ed, "w");
        assert_eq!(ed.cursor_row_byte_col(), (BufferRow(0), 16)); // 'x' (EOF clamp)

        // b backward across tokens
        press_seq(&mut engine, &mut ed, "b");
        assert_eq!(ed.cursor_row_byte_col(), (BufferRow(0), 14));
        press_seq(&mut engine, &mut ed, "b");
        assert_eq!(ed.cursor_row_byte_col(), (BufferRow(0), 12));
        press_seq(&mut engine, &mut ed, "b");
        assert_eq!(ed.cursor_row_byte_col(), (BufferRow(0), 4));

        // Empty lines and whitespace-only lines
        let mut ed2 = editor_with("abc\n\n   def");
        press_seq(&mut engine, &mut ed2, "w");
        assert_eq!(ed2.cursor_row_byte_col(), (BufferRow(1), 0));
        press_seq(&mut engine, &mut ed2, "w");
        assert_eq!(ed2.cursor_row_byte_col(), (BufferRow(2), 3));
        press_seq(&mut engine, &mut ed2, "b");
        assert_eq!(ed2.cursor_row_byte_col(), (BufferRow(1), 0));

        // Whitespace-only line skipped by w/b/e
        let mut ed3 = editor_with("abc\n   \ndef");
        press_seq(&mut engine, &mut ed3, "w");
        assert_eq!(ed3.cursor_row_byte_col(), (BufferRow(2), 0));
        press_seq(&mut engine, &mut ed3, "b");
        assert_eq!(ed3.cursor_row_byte_col(), (BufferRow(0), 0));
        press_seq(&mut engine, &mut ed3, "e");
        assert_eq!(ed3.cursor_row_byte_col(), (BufferRow(0), 2));
        press_seq(&mut engine, &mut ed3, "e");
        assert_eq!(ed3.cursor_row_byte_col(), (BufferRow(2), 2));
    }

    #[test]
    fn insert_modes_autoindent_paste_and_undo_group_coalescing() {
        let mut engine = ModalEngine::new();
        let mut editor = editor_with("  abc");

        // `o` copies indent and coalesces with subsequent typing under one UndoGroupId
        press_seq(&mut engine, &mut editor, "ohello<Esc>");
        assert_eq!(editor.active_buffer().rope().to_string(), "  abc\n  hello");
        assert_eq!(editor.cursor_row_byte_col(), (BufferRow(1), 6));
        assert_eq!(editor.active_buffer().undo_depth(), 1);
        assert!(engine.insert_undo_group().is_none());

        // Single undo reverts `o` + all typed chars and restores original cursor
        editor.undo_active().unwrap();
        assert_eq!(editor.active_buffer().rope().to_string(), "  abc");
        assert_eq!(editor.cursor_row_byte_col(), (BufferRow(0), 0));

        // `I` on whitespace-only line inserts at end of whitespace; `O` opens above with indent
        let mut ed2 = editor_with("  abc");
        press_seq(&mut engine, &mut ed2, "Oxy<Esc>");
        assert_eq!(ed2.active_buffer().rope().to_string(), "  xy\n  abc");
        assert_eq!(ed2.cursor_row_byte_col(), (BufferRow(0), 3));

        // Bracketed paste inserts atomically inside Insert mode
        press_seq(&mut engine, &mut ed2, "A");
        let paste_actions = engine.handle_paste("!\r\nline3".to_owned());
        for a in paste_actions {
            engine.execute_action(a, &mut ed2).unwrap();
        }
        press_seq(&mut engine, &mut ed2, "<Esc>");
        assert_eq!(
            ed2.active_buffer().rope().to_string(),
            "  xy!\nline3\n  abc"
        );
    }

    #[test]
    fn x_and_ex_commands_behave_accurately() {
        let mut engine = ModalEngine::new();
        let mut editor = editor_with("abcd");

        press_seq(&mut engine, &mut editor, "lx");
        assert_eq!(editor.active_buffer().rope().to_string(), "acd");
        assert_eq!(editor.cursor(), CharIdx(1));

        press_seq(&mut engine, &mut editor, "5x");
        assert_eq!(editor.active_buffer().rope().to_string(), "a");
        assert_eq!(editor.cursor(), CharIdx(0));

        // Dirty :q returns DirtyBuffer and sets status message
        press_seq(&mut engine, &mut editor, ":q");
        let err = engine
            .execute_action(Action::SubmitCommand, &mut editor)
            .unwrap_err();
        assert!(matches!(err, ModalError::DirtyBuffer));
        assert!(engine.status_message().is_some());

        // :q! succeeds with Quit (exit code 0)
        press_seq(&mut engine, &mut editor, ":q!");
        assert_eq!(engine.cmdline_snapshot().unwrap().text, "q!");
        let out = engine
            .execute_action(Action::SubmitCommand, &mut editor)
            .unwrap();
        assert_eq!(out, DispatchOutcome::Quit);
        assert_eq!(out.exit_code(), Some(0));

        // :cq succeeds even when dirty with CQuit (exit code 1)
        press_seq(&mut engine, &mut editor, ":cq");
        let out = engine
            .execute_action(Action::SubmitCommand, &mut editor)
            .unwrap();
        assert_eq!(out, DispatchOutcome::CQuit);
        assert_eq!(out.exit_code(), Some(1));

        // :w <path> and :wq write atomically to disk
        let dir = TestDir::new();
        let path = dir.0.join("out.txt");
        let cmd = format!(":w {}", path.display());
        press_seq(&mut engine, &mut editor, &cmd);
        let out = engine
            .execute_action(Action::SubmitCommand, &mut editor)
            .unwrap();
        assert_eq!(out, DispatchOutcome::Continue);
        assert!(!editor.any_dirty());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "a");

        // Unknown Ex command returns UnknownCommand
        press_seq(&mut engine, &mut editor, ":nosuchcmd");
        let err = engine
            .execute_action(Action::SubmitCommand, &mut editor)
            .unwrap_err();
        assert!(matches!(err, ModalError::UnknownCommand(ref c) if c == "nosuchcmd"));
    }

    #[test]
    fn operator_hook_registration_and_dispatch() {
        struct DummyHook(OperatorHookId, Arc<AtomicUsize>);
        impl OperatorHook for DummyHook {
            fn id(&self) -> &OperatorHookId {
                &self.0
            }
            fn execute(&self, ctx: &mut OperatorContext<'_>) -> Result<(), ModalError> {
                self.1.fetch_add(ctx.count, Ordering::SeqCst);
                Ok(())
            }
        }

        let mut engine = ModalEngine::new();
        let mut editor = editor_with("hello");
        let hits = Arc::new(AtomicUsize::new(0));
        let hook_id = OperatorHookId::new("surround.add");
        engine.register_operator_hook(Arc::new(DummyHook(hook_id.clone(), Arc::clone(&hits))));

        let out = engine
            .execute_action(Action::OperatorHook(hook_id.clone()), &mut editor)
            .unwrap();
        assert_eq!(out, DispatchOutcome::Continue);
        assert_eq!(hits.load(Ordering::SeqCst), 1);

        assert!(engine.unregister_operator_hook(&hook_id).is_some());
        let err = engine
            .execute_action(Action::OperatorHook(hook_id), &mut editor)
            .unwrap_err();
        assert!(matches!(err, ModalError::HookError(_)));
    }

    #[test]
    fn insert_positions_cr_bs_and_multibyte_utf8() {
        let mut engine = ModalEngine::new();

        // `i`, `a`, `I` (normal + ws-only), `A`, `<Esc>` at col 0 vs mid-line
        let mut ed = editor_with("   abc");
        press_seq(&mut engine, &mut ed, "IX<Esc>");
        assert_eq!(ed.active_buffer().rope().to_string(), "   Xabc");
        assert_eq!(ed.cursor_row_byte_col(), (BufferRow(0), 3));

        let mut ws_only = editor_with("   ");
        press_seq(&mut engine, &mut ws_only, "IX<Esc>");
        assert_eq!(ws_only.active_buffer().rope().to_string(), "   X");
        assert_eq!(ws_only.cursor_row_byte_col(), (BufferRow(0), 3));

        // `i<Esc>` at col 0 stays at col 0; `a` on empty line works
        let mut empty = editor_with("");
        press_seq(&mut engine, &mut empty, "i<Esc>");
        assert_eq!(empty.cursor(), CharIdx(0));
        press_seq(&mut engine, &mut empty, "aZ<Esc>");
        assert_eq!(empty.active_buffer().rope().to_string(), "Z");
        assert_eq!(empty.cursor(), CharIdx(0));

        // `<CR>` inside leading indent strips remaining indent, `<BS>` joins lines
        let mut cr_ed = editor_with("   abc");
        press_seq(&mut engine, &mut cr_ed, "li<CR>X<Esc>");
        assert_eq!(cr_ed.active_buffer().rope().to_string(), " \n Xabc");
        assert_eq!(cr_ed.cursor_row_byte_col(), (BufferRow(1), 1));

        let mut bs_ed = editor_with("abc\ndef");
        let mut bs_engine = ModalEngine::new();
        press_seq(&mut bs_engine, &mut bs_ed, "ji<BS><Esc>");
        assert_eq!(bs_ed.active_buffer().rope().to_string(), "abcdef");
        assert_eq!(bs_ed.cursor_row_byte_col(), (BufferRow(0), 2));

        // Multi-byte UTF-8 chars (`a🦀b c`) across motions, `x`, `a`, `<Esc>`
        let mut utf_ed = editor_with("a🦀b c");
        press_seq(&mut engine, &mut utf_ed, "w");
        assert_eq!(utf_ed.cursor(), CharIdx(1)); // '🦀'
        press_seq(&mut engine, &mut utf_ed, "e");
        assert_eq!(utf_ed.cursor(), CharIdx(2)); // 'b'
        press_seq(&mut engine, &mut utf_ed, "b");
        assert_eq!(utf_ed.cursor(), CharIdx(1)); // '🦀'
        press_seq(&mut engine, &mut utf_ed, "w");
        assert_eq!(utf_ed.cursor(), CharIdx(2)); // 'b'
        press_seq(&mut engine, &mut utf_ed, "x");
        assert_eq!(utf_ed.active_buffer().rope().to_string(), "a🦀 c");
        assert_eq!(utf_ed.cursor(), CharIdx(2)); // ' '
        press_seq(&mut engine, &mut utf_ed, "ha!<Esc>");
        assert_eq!(utf_ed.active_buffer().rope().to_string(), "a🦀! c");
        assert_eq!(utf_ed.cursor(), CharIdx(2)); // '!'
    }

    #[test]
    fn command_mode_editing_wq_noh_and_state_snapshot() {
        let mut engine = ModalEngine::new();
        let mut editor = editor_with("hello");
        engine.set_search_highlight_active(true);
        assert!(engine.search_highlight_active());

        // Normal-mode paste is ignored safely
        assert!(engine.handle_paste("ignored".to_owned()).is_empty());

        // `:noh` clears search highlight
        press_seq(&mut engine, &mut editor, ":noh");
        let state = engine.state();
        assert_eq!(state.mode, Mode::Command);
        assert_eq!(state.cmdline.as_ref().unwrap().text, "noh");
        assert_eq!(state.cmdline.as_ref().unwrap().prompt, ':');
        engine
            .execute_action(Action::SubmitCommand, &mut editor)
            .unwrap();
        assert_eq!(engine.mode(), Mode::Normal);
        assert!(!engine.search_highlight_active());

        // `<BS>` on empty cmdline returns to Normal mode; `<Esc>` cancels non-empty cmdline
        press_seq(&mut engine, &mut editor, ":x");
        assert_eq!(engine.cmdline_snapshot().unwrap().text, "x");
        press_seq(&mut engine, &mut editor, "<BS>");
        assert_eq!(engine.mode(), Mode::Command);
        assert_eq!(engine.cmdline_snapshot().unwrap().text, "");
        press_seq(&mut engine, &mut editor, "<BS>");
        assert_eq!(engine.mode(), Mode::Normal);

        press_seq(&mut engine, &mut editor, ":quit<Esc>");
        assert_eq!(engine.mode(), Mode::Normal);
        assert!(engine.cmdline_snapshot().is_none());

        // `:wq` fails with NoFileName on unnamed buffer, succeeds when path is bound
        press_seq(&mut engine, &mut editor, ":wq");
        assert!(matches!(
            engine.execute_action(Action::SubmitCommand, &mut editor),
            Err(ModalError::Io(_))
        ));

        let dir = TestDir::new();
        let path = dir.0.join("wq.txt");
        let mut named = EditorState::new();
        named.open_text("before", Some(path.clone()));
        press_seq(&mut engine, &mut named, "A!<Esc>:wq");
        let out = engine
            .execute_action(Action::SubmitCommand, &mut named)
            .unwrap();
        assert_eq!(out, DispatchOutcome::Quit);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "before!");

        // `ExCommand::parse` edge cases
        assert_eq!(ExCommand::parse("   ").unwrap(), ExCommand::NoOp);
        assert!(matches!(
            ExCommand::parse(":q extra"),
            Err(ModalError::InvalidCommandArgs(_))
        ));
        assert!(matches!(
            ExCommand::parse(":bogus"),
            Err(ModalError::UnknownCommand(_))
        ));
    }

    #[test]
    fn gg_pending_timeout_and_abort() {
        let mut engine = ModalEngine::new();
        let c = ctx();
        engine.set_timeoutlen(Duration::from_millis(300));
        assert_eq!(engine.timeoutlen(), Duration::from_millis(300));

        // Pressing `5g` starts pending timeout
        assert!(engine.handle_key(KeyPress::char('5'), &c).is_empty());
        assert!(engine.handle_key(KeyPress::char('g'), &c).is_empty());
        assert_eq!(engine.count(), Some(5));
        assert!(engine.pending_timeout().is_some());

        // Timeout clears single `g` and count cleanly
        assert!(engine.on_timeout().is_empty());
        assert!(engine.pending_timeout().is_none());
        assert_eq!(engine.count(), None);

        // `5gg` emits BufferStart(Some(5))
        assert!(engine.handle_key(KeyPress::char('5'), &c).is_empty());
        assert!(engine.handle_key(KeyPress::char('g'), &c).is_empty());
        let actions = engine.handle_key(KeyPress::char('g'), &c);
        assert_eq!(actions, vec![Action::BufferStart(Some(5))]);
        assert!(engine.pending_timeout().is_none());
    }

    #[test]
    fn autoindent_cleanup_graphemes_and_ex_xit_regressions() {
        // Autoindent cleanup on immediate <Esc> / <CR>, preserved after non-blank edit
        let mut eng = ModalEngine::new();
        let mut ed = editor_with("  abc");
        press_seq(&mut eng, &mut ed, "o<Esc>");
        assert_eq!(ed.active_buffer().rope().to_string(), "  abc\n");
        assert_eq!(ed.cursor_row_byte_col(), (BufferRow(1), 0));
        ed.undo_active().unwrap();
        assert_eq!(ed.active_buffer().rope().to_string(), "  abc");

        let mut ed2 = editor_with("  abc");
        press_seq(&mut eng, &mut ed2, "O<Esc>");
        assert_eq!(ed2.active_buffer().rope().to_string(), "\n  abc");
        assert_eq!(ed2.cursor_row_byte_col(), (BufferRow(0), 0));

        let mut ed3 = editor_with("  abc");
        press_seq(&mut eng, &mut ed3, "o<CR>x<Esc>");
        assert_eq!(ed3.active_buffer().rope().to_string(), "  abc\n\n  x");
        assert_eq!(ed3.cursor_row_byte_col(), (BufferRow(2), 2));

        let mut ed4 = editor_with("  abc");
        press_seq(&mut eng, &mut ed4, "ox<BS><Esc>");
        assert_eq!(ed4.active_buffer().rope().to_string(), "  abc\n  ");

        let mut ed5 = editor_with("  abc");
        press_seq(&mut eng, &mut ed5, "o   <Esc>");
        assert_eq!(ed5.active_buffer().rope().to_string(), "  abc\n     ");
        assert_eq!(ed5.cursor_row_byte_col(), (BufferRow(1), 4));

        // Grapheme-cluster atomicity across curswant, w/b/e, a/<BS>/<Esc>, and x
        let mut g_ed = editor_with("e\u{0301}xy\na\ne\u{0301}zw");
        press_seq(&mut eng, &mut g_ed, "ljj");
        assert_eq!(g_ed.cursor_row_byte_col(), (BufferRow(2), 3));

        let mut bs_comb = editor_with("e\u{0301}a");
        press_seq(&mut eng, &mut bs_comb, "li<BS><Esc>");
        assert_eq!(bs_comb.active_buffer().rope().to_string(), "a");
        assert_eq!(bs_comb.cursor_row_byte_col(), (BufferRow(0), 0));

        // `:x` on clean unnamed succeeds, dirty unnamed errors with NoFileName, dirty named writes+quits
        let mut clean_ed = editor_with("");
        press_seq(&mut eng, &mut clean_ed, ":x");
        let out = eng
            .execute_action(Action::SubmitCommand, &mut clean_ed)
            .unwrap();
        assert_eq!(out, DispatchOutcome::Quit);

        let mut dirty_unnamed = editor_with("");
        press_seq(&mut eng, &mut dirty_unnamed, "ihi<Esc>:x");
        assert!(matches!(
            eng.execute_action(Action::SubmitCommand, &mut dirty_unnamed),
            Err(ModalError::Io(ruvi_core::io::IoError::NoFileName))
        ));

        let dir = TestDir::new();
        let path = dir.0.join("xit.txt");
        let mut dirty_named = EditorState::new();
        dirty_named.open_text("old", Some(path.clone()));
        press_seq(&mut eng, &mut dirty_named, "A!<Esc>:xit");
        let out = eng
            .execute_action(Action::SubmitCommand, &mut dirty_named)
            .unwrap();
        assert_eq!(out, DispatchOutcome::Quit);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "old!");
    }

    #[test]
    fn shifted_key_dispatch_control_char_guard_and_gt_notation() {
        let mut engine = ModalEngine::new();
        let mut editor = editor_with("line1\nline2");
        let c = ctx();

        // Shifted unshifted chars (simulating CSI u without REPORT_ALTERNATE_KEYS)
        // `Char('g') + SHIFT` -> `G` (BufferEnd)
        let actions = engine.handle_key(KeyPress::new(KeyCode::Char('g'), KeyModifiers::SHIFT), &c);
        assert_eq!(actions, vec![Action::BufferEnd(None)]);
        for a in actions {
            engine.execute_action(a, &mut editor).unwrap();
        }
        assert_eq!(editor.cursor_row_byte_col(), (BufferRow(1), 0));

        // `Char(';') + SHIFT` -> `:` (EnterCommand)
        let actions = engine.handle_key(KeyPress::new(KeyCode::Char(';'), KeyModifiers::SHIFT), &c);
        assert_eq!(actions, vec![Action::EnterCommand]);
        for a in actions {
            engine.execute_action(a, &mut editor).unwrap();
        }
        assert_eq!(engine.mode(), Mode::Command);

        // `Char('1') + SHIFT` in Command mode -> CommandInput('!')
        assert_eq!(
            engine.handle_key(KeyPress::new(KeyCode::Char('1'), KeyModifiers::SHIFT), &c),
            vec![Action::CommandInput('!')]
        );
        engine
            .execute_action(Action::CancelCommand, &mut editor)
            .unwrap();

        // Insert mode: shifted ASCII, US punctuation, non-ASCII, and control-char rejection
        engine
            .execute_action(Action::EnterInsert(InsertPos::LineEnd), &mut editor)
            .unwrap();
        assert_eq!(
            engine.handle_key(KeyPress::new(KeyCode::Char('a'), KeyModifiers::SHIFT), &c),
            vec![Action::InsertChar('A')]
        );
        assert_eq!(
            engine.handle_key(KeyPress::new(KeyCode::Char('1'), KeyModifiers::SHIFT), &c),
            vec![Action::InsertChar('!')]
        );
        assert_eq!(
            engine.handle_key(KeyPress::new(KeyCode::Char('é'), KeyModifiers::SHIFT), &c),
            vec![Action::InsertChar('É')]
        );

        // Control chars are rejected in Insert mode, while Tab/Enter still work
        for ctrl_ch in ['\x00', '\x01', '\x08', '\x1b', '\x7f', '\u{0085}'] {
            assert!(
                engine
                    .handle_key(KeyPress::char(ctrl_ch), &c)
                    .is_empty(),
                "control char {ctrl_ch:?} must not insert in Insert mode"
            );
        }
        assert_eq!(
            engine.handle_key(KeyPress::new(KeyCode::Tab, KeyModifiers::NONE), &c),
            vec![Action::InsertChar('\t')]
        );
        assert_eq!(
            engine.handle_key(KeyPress::new(KeyCode::Enter, KeyModifiers::NONE), &c),
            vec![Action::Newline]
        );

        // `<gt>` notation works in keymap bindings
        engine
            .registry_mut()
            .bind_notation(
                KeyScope::Global(Mode::Normal),
                "<gt>",
                Action::Custom(CommandId::new("indent")),
                "indent",
            )
            .unwrap();
        engine
            .execute_action(Action::ExitInsert, &mut editor)
            .unwrap();
        assert_eq!(
            engine.handle_key(KeyPress::char('>'), &c),
            vec![Action::Custom(CommandId::new("indent"))]
        );
    }

    #[test]
    fn normal_multi_key_unmatched_recovery_and_g_abort() {
        let mut engine = ModalEngine::new();
        let c = ctx();

        // `<leader>u` (prev.len() == 2 from `<leader>uw`) followed by `j` discards `<leader>u`
        // and dispatches `j` (MoveDown(1)).
        assert!(engine.handle_key(KeyPress::char(' '), &c).is_empty());
        assert!(engine.handle_key(KeyPress::char('u'), &c).is_empty());
        assert_eq!(engine.pending_keys().len(), 2);
        let actions = engine.handle_key(KeyPress::char('j'), &c);
        assert_eq!(actions, vec![Action::MoveDown(1)]);
        assert!(engine.pending_keys().is_empty());
        assert!(engine.pending_timeout().is_none());

        // `<leader>u` followed by `g` discards `<leader>u` and starts `g` pending, then `g` -> BufferStart
        assert!(engine.handle_key(KeyPress::char(' '), &c).is_empty());
        assert!(engine.handle_key(KeyPress::char('u'), &c).is_empty());
        assert!(engine.handle_key(KeyPress::char('g'), &c).is_empty());
        assert_eq!(engine.pending_keys().as_slice(), &[KeyPress::char('g')]);
        assert_eq!(
            engine.handle_key(KeyPress::char('g'), &c),
            vec![Action::BufferStart(None)]
        );

        // `<leader>u` followed by `<Esc>` aborts both without emitting ClearSearchHighlight
        assert!(engine.handle_key(KeyPress::char(' '), &c).is_empty());
        assert!(engine.handle_key(KeyPress::char('u'), &c).is_empty());
        assert!(
            engine
                .handle_key(KeyPress::new(KeyCode::Esc, KeyModifiers::NONE), &c)
                .is_empty()
        );
        assert!(engine.pending_keys().is_empty());

        // Built-in `'g'` prefix + unbound key (`j`) still aborts both per Vim
        assert!(engine.handle_key(KeyPress::char('g'), &c).is_empty());
        assert!(engine.handle_key(KeyPress::char('j'), &c).is_empty());
        assert!(engine.pending_keys().is_empty());
        assert!(engine.pending_timeout().is_none());
    }

    #[test]
    fn insert_and_command_pending_key_resolution_and_timeout() {
        let mut engine = ModalEngine::new();
        let mut editor = editor_with("hello");
        let c = ctx();

        // Bind `jk` -> ExitInsert and `abc` -> Custom("abc") in Insert mode
        engine
            .registry_mut()
            .bind_notation(
                KeyScope::Global(Mode::Insert),
                "jk",
                Action::ExitInsert,
                "exit insert",
            )
            .unwrap();
        engine
            .registry_mut()
            .bind_notation(
                KeyScope::Global(Mode::Insert),
                "abc",
                Action::Custom(CommandId::new("abc")),
                "three-key insert map",
            )
            .unwrap();

        engine
            .execute_action(Action::EnterInsert(InsertPos::LineEnd), &mut editor)
            .unwrap();

        // Exact match `jk` exits Insert mode without inserting `j` or `k`
        assert!(engine.handle_key(KeyPress::char('j'), &c).is_empty());
        assert!(engine.pending_timeout().is_some());
        assert_eq!(
            engine.handle_key(KeyPress::char('k'), &c),
            vec![Action::ExitInsert]
        );
        assert!(engine.pending_timeout().is_none());

        // Unmatched continuation `jz` flushes `j` and `z` literally
        assert!(engine.handle_key(KeyPress::char('j'), &c).is_empty());
        assert_eq!(
            engine.handle_key(KeyPress::char('z'), &c),
            vec![Action::InsertChar('j'), Action::InsertChar('z')]
        );
        assert!(engine.pending_timeout().is_none());

        // Unmatched continuation `j` followed by start of another binding `abc`:
        // flushes `j`, keeps `a` pending, then resolves `abc`
        assert!(engine.handle_key(KeyPress::char('j'), &c).is_empty());
        assert_eq!(
            engine.handle_key(KeyPress::char('a'), &c),
            vec![Action::InsertChar('j')]
        );
        assert!(engine.pending_timeout().is_some());
        assert!(engine.handle_key(KeyPress::char('b'), &c).is_empty());
        assert_eq!(
            engine.handle_key(KeyPress::char('c'), &c),
            vec![Action::Custom(CommandId::new("abc"))]
        );
        assert!(engine.pending_timeout().is_none());

        // Repeated prefix `jjk`: first `j` flushes, second `j` stays pending, `k` matches `jk`
        assert!(engine.handle_key(KeyPress::char('j'), &c).is_empty());
        assert_eq!(
            engine.handle_key(KeyPress::char('j'), &c),
            vec![Action::InsertChar('j')]
        );
        assert!(engine.pending_timeout().is_some());
        assert_eq!(
            engine.handle_key(KeyPress::char('k'), &c),
            vec![Action::ExitInsert]
        );
        assert!(engine.pending_timeout().is_none());

        // Timeout flushes single pending `j` and multi-key pending `ab`
        assert!(engine.handle_key(KeyPress::char('j'), &c).is_empty());
        assert_eq!(engine.on_timeout(), vec![Action::InsertChar('j')]);
        assert!(engine.pending_timeout().is_none());

        assert!(engine.handle_key(KeyPress::char('a'), &c).is_empty());
        assert!(engine.handle_key(KeyPress::char('b'), &c).is_empty());
        assert_eq!(
            engine.on_timeout(),
            vec![Action::InsertChar('a'), Action::InsertChar('b')]
        );
        assert!(engine.pending_timeout().is_none());

        // Command mode pending resolution (`qq` -> CancelCommand, `qz` -> literal fallback, timeout)
        engine
            .registry_mut()
            .bind_notation(
                KeyScope::Global(Mode::Command),
                "qq",
                Action::CancelCommand,
                "cancel cmd",
            )
            .unwrap();
        engine
            .execute_action(Action::EnterCommand, &mut editor)
            .unwrap();

        assert!(engine.handle_key(KeyPress::char('q'), &c).is_empty());
        assert!(engine.pending_timeout().is_some());
        assert_eq!(
            engine.handle_key(KeyPress::char('q'), &c),
            vec![Action::CancelCommand]
        );
        assert!(engine.pending_timeout().is_none());

        assert!(engine.handle_key(KeyPress::char('q'), &c).is_empty());
        assert_eq!(
            engine.handle_key(KeyPress::char('w'), &c),
            vec![Action::CommandInput('q'), Action::CommandInput('w')]
        );

        assert!(engine.handle_key(KeyPress::char('q'), &c).is_empty());
        assert_eq!(engine.on_timeout(), vec![Action::CommandInput('q')]);
        assert!(engine.pending_timeout().is_none());
    }
}
