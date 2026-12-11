#![forbid(unsafe_code)]
//! Modal editing engine, layered keymap scopes, and typed actions for Ruvi.
//!
//! This crate sits on top of [`ruvi_core`] without terminal or async-runtime
//! dependencies, providing deterministic Vim-compatible mode handling,
//! composable grammar (`[count]["reg]<op>[count]<motion|textobj>`), Visual
//! `Char`/`Line`/`Block` modes, macros, marks, layered keymap resolution,
//! Ex command parsing/execution, and extensible operator hooks.

pub mod actions;
pub(crate) mod ai;
pub(crate) mod autopairs;
pub mod ex;
pub mod grammar;
pub mod hints;
pub(crate) mod lua_pattern;
pub mod macros;
pub mod motions;
pub mod scopes;
pub mod search;

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ruvi_core::buffer::Buffer;
use ruvi_core::coords::{BufferRow, ByteIdx, CharIdx};
use ruvi_core::editor::{
    BufferId, CmdlineSnapshot, EditorState, QfWindowKind, VisualSelectionKind,
    VisualSelectionSnapshot, WindowId,
};
use ruvi_core::io;
use ruvi_core::layout::{LayoutError, NavDirection, SplitAxis};
use ruvi_core::registers::{RegisterEntry, RegisterKind, RegisterName};
use ruvi_core::tx::{ChangeSet, Edit, Transaction, TxOrigin, UndoGroupId};

pub use actions::{
    Action, AiSearch, BoolOption, CommandId, Direction, ExCommand, FindCharKind, IncCommandMode,
    InsertPos, ModalError, Mode, MotionKind, NumberOption, OperatorContext, OperatorHook,
    OperatorHookId, OperatorKind, OperatorTarget, SetOptionOp, TextObjectKind, TextObjectSpec,
    VisualKind,
};
pub use ex::{
    ConfirmChoice, ConfirmPrompt, ConfirmSubStep, ConfirmSubstituteSession, LineAddr, LineRange,
    SubstituteFlags, SubstituteOutcome, SubstitutePreview, SubstitutePreviewLine, SubstituteSpec,
    compute_substitute_preview, compute_substitute_preview_at, execute_substitute,
    parse_ex_command, parse_live_substitute, parse_set_option, parse_substitute,
    resolve_line_range, translate_vim_replacement,
};
pub use hints::{KeyHintKind, KeyHints, is_hint_trigger};
pub use macros::{MAX_MACRO_DEPTH, MAX_MACRO_STEPS};
pub use scopes::{
    KeyCode, KeyContinuation, KeyModifiers, KeyPress, KeyResolution, KeyScope, KeySequence,
    KeymapEntry, KeymapRegistry, ScopeContext,
};
pub use search::{
    MAX_SEARCH_HISTORY, ProjectedSearchHighlights, SearchDirection, SearchEngine, SearchError,
    SearchJump, SearchMatch, SearchOptions, compile_search_regex, find_all_matches, find_next,
    project_matches_to_highlights, strip_case_flags, whole_word_pattern, word_under_cursor,
};

use grammar::{
    BlockInsertSession, GrammarState, LastVisualState, RepeatableEdit, VisualRepeatOp, VisualState,
    apply_count_to_action, builtin_multi_key_sequence, builtin_normal_single_key_or_substate,
    count_digit_for, is_builtin_prefix, longest_exact_prefix, resolve_literal_arg,
    resolve_registry_step,
};
use macros::MacroRecorder;
use motions::{
    AlignCursorRow, LineGraphemes, MotionState, RangeShape, ResolvedRange, char_display_width,
    char_idx_to_row_char_col, clamp_cursor_to_normal_grapheme, current_display_col,
    cursor_row_char_col, execute_motion, is_line_all_vim_blank, leading_indent_string,
    line_content_char_len, linewise_range, resolve_motion_range, resolve_text_object,
    scroll_align_cursor, scroll_full_page, scroll_half_page, scroll_lines, set_cursor_row_char_col,
};

/// `mini.surround`'s default `n_lines`.
pub const DEFAULT_SURROUND_N_LINES: usize = 20;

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
    /// Host should open embedded `:help` for an optional topic.
    OpenHelp(Option<String>),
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

impl ExCommand {
    /// Parses a Command-mode input string (with or without leading `':'`) into an [`ExCommand`].
    pub fn parse(raw: &str) -> Result<Self, ModalError> {
        ex::parse_ex_command(raw)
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
            Self::Split(path) => Some(Action::SplitWindow {
                axis: SplitAxis::Horizontal,
                path: path.clone(),
            }),
            Self::VSplit(path) => Some(Action::SplitWindow {
                axis: SplitAxis::Vertical,
                path: path.clone(),
            }),
            Self::Close => Some(Action::CloseWindow),
            Self::Only => Some(Action::OnlyWindow),
            Self::TabNext => Some(Action::NextTab(1)),
            Self::TabPrev => Some(Action::PrevTab(1)),
            Self::ForceWrite(_) | Self::ForceWriteQuit | Self::Exit | Self::ForceExit => None,
            other => Some(Action::RunEx(other.clone())),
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CmdlineKind {
    Ex,
    SearchForward,
    SearchBackward,
}

#[derive(Clone, Debug)]
enum ActiveInsertKind {
    Normal {
        pos: InsertPos,
        count: usize,
    },
    ChangeTarget {
        register: Option<RegisterName>,
        count: usize,
        target: OperatorTarget,
    },
    SubstituteChars {
        register: Option<RegisterName>,
        count: usize,
    },
    SubstituteLines {
        register: Option<RegisterName>,
        count: usize,
    },
    VisualChange {
        kind: VisualKind,
        row_span: usize,
        col_span: usize,
    },
    BlockInsert(BlockInsertSession),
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
    cmdline_kind: CmdlineKind,
    saved_visual_for_search: Option<VisualState>,
    status_message: Option<String>,
    search_highlight_active: bool,
    search_engine: SearchEngine,
    last_current_match: Option<SearchMatch>,
    ex_history: Vec<String>,
    history_cursor: Option<usize>,
    history_draft: String,
    inccommand: IncCommandMode,
    confirm_on_ex: bool,
    autoread: bool,
    pending_confirm: Option<ConfirmPrompt>,
    pending_sub_confirm: Option<ConfirmSubstituteSession>,
    insert_undo_group: Option<UndoGroupId>,
    pending_autoindent_row: Option<usize>,
    registry: KeymapRegistry,
    operator_hooks: HashMap<OperatorHookId, Arc<dyn OperatorHook>>,
    last_scope_ctx: Option<ScopeContext>,
    last_buffer_id: Option<BufferId>,
    last_cursor: Option<CharIdx>,
    motion_state: MotionState,
    grammar: GrammarState,
    visual: Option<VisualState>,
    last_visual: Option<LastVisualState>,
    macro_recorder: MacroRecorder,
    last_search: Option<String>,
    last_ex: Option<String>,
    last_inserted: Option<String>,
    active_insert_kind: Option<ActiveInsertKind>,
    active_insert_keys: Vec<KeyPress>,
    active_insert_text: String,
    last_change: Option<RepeatableEdit>,
    replaying_dot: bool,
    key_hints_enabled: bool,
    surround_n_lines: usize,
    /// Running an [`Action::FeedKeys`]: its keys were already recorded.
    feeding_keys: bool,
    /// Insert-mode auto pairs (`nvim-autopairs` defaults).
    autopairs: bool,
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
            cmdline_kind: CmdlineKind::Ex,
            saved_visual_for_search: None,
            status_message: None,
            search_highlight_active: false,
            search_engine: SearchEngine::new(),
            last_current_match: None,
            ex_history: Vec::new(),
            history_cursor: None,
            history_draft: String::new(),
            inccommand: IncCommandMode::Split,
            confirm_on_ex: false,
            autoread: true,
            pending_confirm: None,
            pending_sub_confirm: None,
            insert_undo_group: None,
            pending_autoindent_row: None,
            registry,
            operator_hooks: HashMap::new(),
            last_scope_ctx: None,
            last_buffer_id: None,
            last_cursor: None,
            motion_state: MotionState::default(),
            grammar: GrammarState::default(),
            visual: None,
            last_visual: None,
            macro_recorder: MacroRecorder::new(),
            last_search: None,
            last_ex: None,
            last_inserted: None,
            active_insert_kind: None,
            active_insert_keys: Vec::new(),
            active_insert_text: String::new(),
            last_change: None,
            replaying_dot: false,
            key_hints_enabled: false,
            surround_n_lines: DEFAULT_SURROUND_N_LINES,
            autopairs: false,
            feeding_keys: false,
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
        self.search_engine.set_highlight_active(active);
    }

    /// Returns the active [`SearchOptions`].
    #[must_use]
    pub const fn search_options(&self) -> SearchOptions {
        self.search_engine.options()
    }

    /// Updates [`SearchOptions`] on the internal search engine.
    pub const fn set_search_options(&mut self, opts: SearchOptions) {
        self.search_engine.set_options(opts);
        self.search_highlight_active = self.search_engine.highlight_active();
    }

    /// Returns recorded search history (oldest to newest).
    #[must_use]
    pub fn search_history(&self) -> &[String] {
        self.search_engine.history()
    }

    /// Restores recorded search history (e.g. from `state.bin`).
    pub fn set_search_history(&mut self, history: Vec<String>) {
        self.search_engine.set_history(history);
    }

    /// Returns recorded Ex command history (oldest to newest).
    #[must_use]
    pub fn command_history(&self) -> &[String] {
        &self.ex_history
    }

    /// Restores recorded Ex command history (e.g. from `state.bin`).
    pub fn set_command_history(&mut self, mut history: Vec<String>) {
        if history.len() > MAX_SEARCH_HISTORY {
            let drain = history.len() - MAX_SEARCH_HISTORY;
            history.drain(..drain);
        }
        self.ex_history = history;
    }

    /// Returns whether dirty-buffer operations prompt interactively (`:set confirm`).
    #[must_use]
    pub const fn confirm_on_ex(&self) -> bool {
        self.confirm_on_ex
    }

    /// Enables or disables interactive dirty-buffer confirmation on `:q`/`:qa`/`:bd`/`:e`.
    pub const fn set_confirm_on_ex(&mut self, confirm: bool) {
        self.confirm_on_ex = confirm;
    }

    /// Returns the configured `inccommand` preview mode.
    #[must_use]
    pub const fn inccommand(&self) -> IncCommandMode {
        self.inccommand
    }

    /// Sets the `inccommand` preview mode (`split` / `nosplit`).
    pub const fn set_inccommand(&mut self, mode: IncCommandMode) {
        self.inccommand = mode;
    }

    /// Returns the configured `autoread` flag.
    #[must_use]
    pub const fn autoread(&self) -> bool {
        self.autoread
    }

    /// Sets the `autoread` flag.
    pub const fn set_autoread(&mut self, autoread: bool) {
        self.autoread = autoread;
    }

    /// Returns the most recent search pattern, if any.
    #[must_use]
    pub fn last_search(&self) -> Option<&str> {
        self.search_engine.last_pattern()
    }

    /// Returns `true` if an interactive `:confirm` or `:s/.../c` prompt is awaiting a key.
    #[must_use]
    pub const fn has_pending_confirm(&self) -> bool {
        self.pending_confirm.is_some() || self.pending_sub_confirm.is_some()
    }

    /// Returns the active [`UndoGroupId`] for the current Insert session, if in Insert mode.
    #[must_use]
    pub const fn insert_undo_group(&self) -> Option<UndoGroupId> {
        self.insert_undo_group
    }

    /// Returns the macro register currently being recorded (`q{reg}`), if any.
    #[must_use]
    pub fn recording_macro_register(&self) -> Option<char> {
        self.macro_recorder.recording_register()
    }

    /// Returns the active Visual selection projected for `editor` rendering, if in Visual mode.
    #[must_use]
    pub fn visual_selection_snapshot(
        &self,
        editor: &EditorState,
    ) -> Option<VisualSelectionSnapshot> {
        if !self.mode.is_visual() {
            return None;
        }
        let vis = self.visual?;
        let kind = match vis.kind {
            VisualKind::Char => VisualSelectionKind::Char,
            VisualKind::Line => VisualSelectionKind::Line,
            VisualKind::Block => VisualSelectionKind::Block,
        };
        Some(VisualSelectionSnapshot {
            kind,
            anchor: vis.anchor,
            cursor: editor.cursor(),
            block_want_eol: vis.block_want_eol,
        })
    }

    /// Exits Visual mode to Normal mode when window or tab focus changes externally (e.g. mouse click).
    pub fn exit_visual_on_focus_change(&mut self) {
        self.visual = None;
        self.grammar.clear();
        if self.mode.is_visual() || self.mode == Mode::OperatorPending {
            self.mode = Mode::Normal;
        }
    }

    /// Handles a left-button mouse press inside the active window (`mouse=a`).
    ///
    /// Like Neovim's `<LeftMouse>`, a press ends any active Visual selection (recording
    /// `'<`/`'>` and `gv` state) and cancels a pending operator. The caller then moves the
    /// cursor to the clicked position.
    pub fn mouse_press(&mut self, editor: &mut EditorState) {
        if self.mode.is_visual() {
            self.grammar.clear();
            self.finish_visual_to_normal(editor);
        } else if self.mode == Mode::OperatorPending {
            self.grammar.clear();
            self.mode = Mode::Normal;
        }
    }

    /// Handles a left-button mouse drag to `target` inside the active window (`mouse=a`).
    ///
    /// Like Neovim's `<LeftDrag>`: from Normal (or Insert, which is left first) it starts a
    /// characterwise Visual selection anchored where the button was pressed (the current
    /// cursor); in Visual mode it only extends the selection. The cursor follows `target`.
    ///
    /// # Errors
    ///
    /// Returns [`ModalError`] when leaving Insert mode fails.
    pub fn mouse_drag(
        &mut self,
        editor: &mut EditorState,
        target: CharIdx,
    ) -> Result<(), ModalError> {
        match self.mode {
            Mode::Visual(_) => {}
            // A drag that has not left the pressed cell does not start a selection.
            _ if target == editor.cursor() => return Ok(()),
            Mode::Normal | Mode::OperatorPending | Mode::Insert => {
                let anchor = editor.cursor();
                if self.mode == Mode::Insert {
                    self.exit_insert(editor)?;
                }
                self.grammar.clear();
                let max_char = editor.active_buffer().len_chars();
                let anchor = CharIdx(anchor.0.min(max_char));
                self.mode = Mode::Visual(VisualKind::Char);
                self.visual = Some(VisualState {
                    kind: VisualKind::Char,
                    anchor,
                    block_want_eol: false,
                });
            }
            Mode::Command | Mode::Select => return Ok(()),
        }
        editor.set_cursor(target);
        Ok(())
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
            let prompt = match self.cmdline_kind {
                CmdlineKind::Ex => ':',
                CmdlineKind::SearchForward => '/',
                CmdlineKind::SearchBackward => '?',
            };
            Some(CmdlineSnapshot {
                prompt,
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
        if self.pending_keys.is_empty() || self.holds_pending_prefix() {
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
                if seq.len() == 1
                    && !is_builtin_prefix(
                        seq.as_slice()[0],
                        self.mode,
                        self.grammar.pending_op.is_some(),
                    )
                {
                    let mut c = count;
                    return builtin_normal_single_key_or_substate(
                        seq.as_slice()[0],
                        &mut self.mode,
                        &mut c,
                        &mut self.grammar,
                        self.macro_recorder.is_recording(),
                    );
                }
                if self.mode == Mode::OperatorPending {
                    self.grammar.clear();
                    self.mode = Mode::Normal;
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

        if self.mode == Mode::Insert && !self.replaying_dot {
            self.active_insert_keys.push(key);
        }

        let actions = match self.mode {
            Mode::Normal | Mode::Visual(_) | Mode::OperatorPending => {
                self.handle_normal_key(key, ctx)
            }
            Mode::Insert | Mode::Select => self.handle_insert_key(key, ctx),
            Mode::Command => self.handle_command_key(key, ctx),
        };
        let actions = self.take_surround_add_target(actions);

        let is_stop_macro = actions.contains(&Action::StopMacroRecord);
        if self.macro_recorder.is_recording() && !is_stop_macro && !self.feeding_keys {
            self.macro_recorder.record_key(key);
        }
        actions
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
        if self.pending_confirm.is_some() || self.pending_sub_confirm.is_some() {
            return vec![Action::ConfirmKey(key)];
        }

        // Literal-argument substates strictly bypass `KeymapRegistry` (SPEC §3.2).
        if let Some(lit) = self.grammar.literal_arg {
            return resolve_literal_arg(
                lit,
                key,
                &mut self.mode,
                &mut self.count,
                &mut self.grammar,
                &mut self.status_message,
            );
        }

        let scopes = ctx.scopes_in_order(self.mode);

        if self.pending_keys.is_empty() {
            // Check numeric count digit before fallback (unless a higher-priority binding exists).
            if let Some(digit) = count_digit_for(key, self.count.is_some())
                && matches!(
                    resolve_registry_step(&self.registry, &scopes, &[key]),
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

            match resolve_registry_step(&self.registry, &scopes, &[key]) {
                KeyResolution::Exact(action) => {
                    let count = self.count.take();
                    self.grammar.clear();
                    return vec![apply_count_to_action(action, count)];
                }
                KeyResolution::Pending => {
                    self.pending_keys.push(key);
                    self.pending_started_at = Some(Instant::now());
                    return Vec::new();
                }
                KeyResolution::Unmatched => {
                    if is_builtin_prefix(key, self.mode, self.grammar.pending_op.is_some())
                        || self.is_surround_prefix(key)
                    {
                        self.pending_keys.push(key);
                        self.pending_started_at = Some(Instant::now());
                        return Vec::new();
                    }
                    return builtin_normal_single_key_or_substate(
                        key,
                        &mut self.mode,
                        &mut self.count,
                        &mut self.grammar,
                        self.macro_recorder.is_recording(),
                    );
                }
            }
        }

        // With key hints on, `<BS>` steps back out of a held prefix.
        if key == KeyPress::new(KeyCode::Backspace, KeyModifiers::NONE)
            && self.holds_pending_prefix()
        {
            self.pending_keys.0.pop();
            if self.pending_keys.is_empty() {
                self.pending_started_at = None;
            }
            return Vec::new();
        }

        // Pending buffer is non-empty: try extending it with `key`.
        let mut candidate = self.pending_keys.clone();
        candidate.push(key);

        match resolve_registry_step(&self.registry, &scopes, candidate.as_slice()) {
            KeyResolution::Exact(action) => {
                self.pending_keys.clear();
                self.pending_started_at = None;
                let count = self.count.take();
                self.grammar.clear();
                vec![apply_count_to_action(action, count)]
            }
            KeyResolution::Pending => {
                self.pending_keys = candidate;
                self.pending_started_at = Some(Instant::now());
                Vec::new()
            }
            KeyResolution::Unmatched => {
                if let Some(actions) = builtin_multi_key_sequence(
                    candidate.as_slice(),
                    &mut self.mode,
                    &mut self.count,
                    &mut self.grammar,
                ) {
                    self.pending_keys.clear();
                    self.pending_started_at = None;
                    return actions;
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

                let has_op = self.grammar.pending_op.is_some();
                if prev.len() == 1 && !is_builtin_prefix(prev.as_slice()[0], self.mode, has_op) {
                    let surround_s = self.is_surround_prefix(prev.as_slice()[0]);
                    let mut c = count;
                    actions.extend(builtin_normal_single_key_or_substate(
                        prev.as_slice()[0],
                        &mut self.mode,
                        &mut c,
                        &mut self.grammar,
                        self.macro_recorder.is_recording(),
                    ));
                    if surround_s {
                        // `s` enters Insert mode when it runs, so `key` must wait for it.
                        actions.push(Action::FeedKeys(vec![key]));
                    } else {
                        actions.extend(self.handle_normal_key(key, ctx));
                    }
                    return actions;
                }

                // If `<Esc>` was pressed to abort a pending sequence, drop both.
                if key == KeyPress::new(KeyCode::Esc, KeyModifiers::NONE) {
                    if self.mode == Mode::OperatorPending {
                        self.grammar.clear();
                        self.mode = Mode::Normal;
                    }
                    return Vec::new();
                }

                // Discard unmatched multi-key sequences (e.g. `<leader>u` + `j`) and
                // re-process `key`, while keeping Vim's built-in prefix + unbound aborting both.
                if !(prev.len() == 1 && is_builtin_prefix(prev.as_slice()[0], self.mode, has_op)) {
                    return self.handle_normal_key(key, ctx);
                }

                if self.mode == Mode::OperatorPending {
                    self.grammar.clear();
                    self.mode = Mode::Normal;
                }
                Vec::new()
            }
        }
    }

    fn handle_insert_key(&mut self, key: KeyPress, ctx: &ScopeContext) -> Vec<Action> {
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
            self.motion_state.curswant = None;
            self.motion_state.visual_curswant = None;
            if self.last_buffer_id != Some(active_buf) {
                self.pending_autoindent_row = None;
            }
        }

        let res = self.dispatch_action(action, editor);
        match res {
            Ok(outcome) => {
                self.last_buffer_id = Some(editor.active_buffer_id());
                self.last_cursor = Some(editor.cursor());
                Ok(outcome)
            }
            Err(err) => {
                self.status_message = Some(err.to_string());
                self.last_buffer_id = Some(editor.active_buffer_id());
                self.last_cursor = Some(editor.cursor());
                Err(err)
            }
        }
    }

    fn dispatch_action(
        &mut self,
        action: Action,
        editor: &mut EditorState,
    ) -> Result<DispatchOutcome, ModalError> {
        let vkind = match self.mode {
            Mode::Visual(k) => Some(k),
            _ => None,
        };
        let allow_eol = self.mode == Mode::Insert;

        match action {
            // --- Motions ---
            Action::MoveLeft(count) => {
                self.apply_motion_action(MotionKind::Left, count, editor, allow_eol, vkind);
                Ok(DispatchOutcome::Continue)
            }
            Action::MoveRight(count) => {
                self.apply_motion_action(MotionKind::Right, count, editor, allow_eol, vkind);
                Ok(DispatchOutcome::Continue)
            }
            Action::MoveDown(count) => {
                self.apply_motion_action(MotionKind::Down, count, editor, allow_eol, vkind);
                Ok(DispatchOutcome::Continue)
            }
            Action::MoveUp(count) => {
                self.apply_motion_action(MotionKind::Up, count, editor, allow_eol, vkind);
                Ok(DispatchOutcome::Continue)
            }
            Action::WordForward(count) => {
                self.apply_motion_action(MotionKind::WordForward, count, editor, false, vkind);
                Ok(DispatchOutcome::Continue)
            }
            Action::WordBack(count) => {
                self.apply_motion_action(MotionKind::WordBack, count, editor, false, vkind);
                Ok(DispatchOutcome::Continue)
            }
            Action::WordEnd(count) => {
                self.apply_motion_action(MotionKind::WordEnd, count, editor, false, vkind);
                Ok(DispatchOutcome::Continue)
            }
            Action::LineStart => {
                self.apply_motion_action(MotionKind::LineStart, 1, editor, false, vkind);
                Ok(DispatchOutcome::Continue)
            }
            Action::FirstNonBlank => {
                self.apply_motion_action(MotionKind::FirstNonBlank, 1, editor, false, vkind);
                Ok(DispatchOutcome::Continue)
            }
            Action::LineEnd(count) => {
                self.apply_motion_action(MotionKind::LineEnd, count, editor, allow_eol, vkind);
                Ok(DispatchOutcome::Continue)
            }
            Action::BufferStart(line) => {
                self.apply_motion_action(MotionKind::BufferStart(line), 1, editor, false, vkind);
                Ok(DispatchOutcome::Continue)
            }
            Action::BufferEnd(line) => {
                self.apply_motion_action(MotionKind::BufferEnd(line), 1, editor, false, vkind);
                Ok(DispatchOutcome::Continue)
            }
            Action::Motion { kind, count } => {
                self.apply_motion_action(kind, count, editor, allow_eol, vkind);
                Ok(DispatchOutcome::Continue)
            }
            Action::FeedKeys(keys) => {
                let was_feeding = std::mem::replace(&mut self.feeding_keys, true);
                let mut outcome = Ok(DispatchOutcome::Continue);
                for kp in keys {
                    let ctx = build_scope_ctx(editor);
                    for a in self.handle_key(kp, &ctx) {
                        outcome = self.dispatch_action(a, editor);
                        if outcome.is_err() {
                            break;
                        }
                    }
                }
                self.feeding_keys = was_feeding;
                outcome
            }
            action @ (Action::SurroundAdd { .. }
            | Action::SurroundDelete { .. }
            | Action::SurroundReplace { .. }) => {
                self.execute_surround(action, editor)?;
                Ok(DispatchOutcome::Continue)
            }
            Action::SelectTextObject { spec, count } => {
                self.select_visual_text_object(spec, count, editor);
                Ok(DispatchOutcome::Continue)
            }

            // --- Scrolling & Viewport ---
            Action::ScrollHalfDown(c) => {
                scroll_half_page(editor, &mut self.motion_state, true, c);
                Ok(DispatchOutcome::Continue)
            }
            Action::ScrollHalfUp(c) => {
                scroll_half_page(editor, &mut self.motion_state, false, c);
                Ok(DispatchOutcome::Continue)
            }
            Action::ScrollPageDown(c) => {
                scroll_full_page(editor, &mut self.motion_state, true, c);
                Ok(DispatchOutcome::Continue)
            }
            Action::ScrollPageUp(c) => {
                scroll_full_page(editor, &mut self.motion_state, false, c);
                Ok(DispatchOutcome::Continue)
            }
            Action::ScrollLineDown(c) => {
                scroll_lines(editor, &mut self.motion_state, c.max(1) as isize);
                Ok(DispatchOutcome::Continue)
            }
            Action::ScrollLineUp(c) => {
                scroll_lines(editor, &mut self.motion_state, -(c.max(1) as isize));
                Ok(DispatchOutcome::Continue)
            }
            Action::ScrollCursorCenter => {
                scroll_align_cursor(editor, AlignCursorRow::Center);
                Ok(DispatchOutcome::Continue)
            }
            Action::ScrollCursorTop => {
                scroll_align_cursor(editor, AlignCursorRow::Top);
                Ok(DispatchOutcome::Continue)
            }
            Action::ScrollCursorBottom => {
                scroll_align_cursor(editor, AlignCursorRow::Bottom);
                Ok(DispatchOutcome::Continue)
            }
            Action::FoldClose(c) => fold_result(editor.fold_close(c)),
            Action::FoldOpen(c) => fold_result(editor.fold_open(c)),
            Action::FoldToggle(c) => fold_result(editor.fold_toggle(c)),
            Action::FoldOpenAll => {
                editor.fold_open_all();
                Ok(DispatchOutcome::Continue)
            }
            Action::FoldCloseAll => {
                editor.fold_close_all();
                Ok(DispatchOutcome::Continue)
            }

            // --- Mode & Editing ---
            Action::EnterInsert(pos) => {
                self.enter_insert(pos, editor)?;
                if !self.replaying_dot {
                    self.active_insert_kind = Some(ActiveInsertKind::Normal { pos, count: 1 });
                    self.active_insert_keys.clear();
                    self.active_insert_text.clear();
                }
                Ok(DispatchOutcome::Continue)
            }
            Action::EnterInsertCount(pos, count) => {
                self.enter_insert(pos, editor)?;
                if !self.replaying_dot {
                    self.active_insert_kind = Some(ActiveInsertKind::Normal {
                        pos,
                        count: count.max(1),
                    });
                    self.active_insert_keys.clear();
                    self.active_insert_text.clear();
                }
                Ok(DispatchOutcome::Continue)
            }
            Action::ExitInsert => {
                self.exit_insert(editor)?;
                Ok(DispatchOutcome::Continue)
            }
            Action::InsertChar(ch) => {
                if self.autopairs_char(ch, editor)? {
                    return Ok(DispatchOutcome::Continue);
                }
                let mut buf = [0u8; 4];
                let text = ch.encode_utf8(&mut buf);
                self.insert_text(text, editor)?;
                if !self.replaying_dot {
                    self.active_insert_text.push(ch);
                }
                Ok(DispatchOutcome::Continue)
            }
            Action::InsertPaste(text) => {
                let normalized = normalize_paste_newlines(&text);
                if !normalized.is_empty() {
                    self.insert_text(&normalized, editor)?;
                    if !self.replaying_dot {
                        self.active_insert_text.push_str(&normalized);
                    }
                }
                Ok(DispatchOutcome::Continue)
            }
            Action::Backspace => {
                if self.autopairs_backspace(editor)? {
                    return Ok(DispatchOutcome::Continue);
                }
                self.insert_backspace(editor)?;
                if !self.replaying_dot {
                    let _ = self.active_insert_text.pop();
                }
                Ok(DispatchOutcome::Continue)
            }
            Action::Newline => {
                if self.autopairs_enter(editor)? {
                    return Ok(DispatchOutcome::Continue);
                }
                self.insert_newline(editor)?;
                if !self.replaying_dot {
                    self.active_insert_text.push('\n');
                }
                Ok(DispatchOutcome::Continue)
            }
            Action::DeleteCharUnderCursor(count) => {
                let on_fold = editor.closed_fold_at(cursor_row_char_col(editor).0);
                if on_fold.is_some() {
                    // `x` on a closed fold deletes the whole fold, like `dd`.
                    self.execute_apply_operator(
                        editor,
                        OperatorKind::Delete,
                        None,
                        1,
                        OperatorTarget::Linewise,
                    )?;
                } else {
                    self.delete_chars_under_cursor(editor, count.max(1))?;
                }
                if !self.replaying_dot {
                    self.last_change = Some(RepeatableEdit::DeleteCharUnderCursor(count.max(1)));
                }
                Ok(DispatchOutcome::Continue)
            }
            Action::DeleteCharBeforeCursor(count) => {
                let on_fold = editor.closed_fold_at(cursor_row_char_col(editor).0);
                if on_fold.is_some() {
                    // `x` on a closed fold deletes the whole fold, like `dd`.
                    self.execute_apply_operator(
                        editor,
                        OperatorKind::Delete,
                        None,
                        1,
                        OperatorTarget::Linewise,
                    )?;
                } else {
                    self.delete_chars_before_cursor(editor, count.max(1))?;
                }
                if !self.replaying_dot {
                    self.last_change = Some(RepeatableEdit::DeleteCharBeforeCursor(count.max(1)));
                }
                Ok(DispatchOutcome::Continue)
            }
            Action::ReplaceChar { ch, count } => {
                self.execute_replace_char(editor, ch, count.max(1))?;
                Ok(DispatchOutcome::Continue)
            }
            Action::SubstituteChars { register, count } => {
                self.execute_substitute_chars(editor, register, count.max(1))?;
                Ok(DispatchOutcome::Continue)
            }
            Action::SubstituteLines { register, count } => {
                self.execute_substitute_lines(editor, register, count.max(1))?;
                Ok(DispatchOutcome::Continue)
            }
            Action::Paste {
                register,
                after,
                count,
            } => {
                self.execute_paste(editor, register, after, count.max(1))?;
                Ok(DispatchOutcome::Continue)
            }
            Action::JoinLines {
                count,
                preserve_spaces,
            } => {
                self.execute_join_lines(editor, count.max(1), preserve_spaces)?;
                Ok(DispatchOutcome::Continue)
            }
            Action::ToggleCaseChar(count) => {
                self.execute_toggle_case(editor, count.max(1))?;
                Ok(DispatchOutcome::Continue)
            }
            Action::ApplyOperator {
                op,
                register,
                count,
                target,
            } => {
                self.execute_apply_operator(editor, op, register, count.max(1), target)?;
                Ok(DispatchOutcome::Continue)
            }
            Action::Undo(count) => {
                for _ in 0..count.max(1) {
                    if editor.undo_active()?.is_none() {
                        break;
                    }
                }
                clamp_cursor_to_normal_grapheme(editor);
                Ok(DispatchOutcome::Continue)
            }
            Action::Redo(count) => {
                for _ in 0..count.max(1) {
                    if editor.redo_active()?.is_none() {
                        break;
                    }
                }
                clamp_cursor_to_normal_grapheme(editor);
                Ok(DispatchOutcome::Continue)
            }
            Action::RepeatLastChange(override_count) => {
                self.execute_repeat_last_change(editor, override_count)?;
                Ok(DispatchOutcome::Continue)
            }
            Action::ClearSearchHighlight => {
                self.search_engine.clear_highlight();
                self.search_highlight_active = false;
                self.last_current_match = None;
                editor.clear_search_highlights();
                self.status_message = None;
                Ok(DispatchOutcome::Continue)
            }
            Action::EnterSearch(dir) => {
                if let Mode::Visual(_) = self.mode {
                    self.saved_visual_for_search = self.visual.take();
                }
                let origin = (editor.cursor(), editor.active_window().top_visual_row);
                self.search_engine.set_incsearch_origin(Some(origin));
                self.mode = Mode::Command;
                self.cmdline_kind = match dir {
                    SearchDirection::Forward => CmdlineKind::SearchForward,
                    SearchDirection::Backward => CmdlineKind::SearchBackward,
                };
                self.cmdline.clear();
                self.cmdline_cursor = 0;
                self.history_cursor = None;
                self.history_draft.clear();
                self.status_message = None;
                Ok(DispatchOutcome::Continue)
            }
            Action::RepeatSearch { reverse, count } => {
                self.execute_repeat_search(editor, reverse, count.max(1))?;
                Ok(DispatchOutcome::Continue)
            }
            Action::SearchWordUnderCursor { forward, count } => {
                self.execute_word_search(editor, forward, count.max(1))?;
                Ok(DispatchOutcome::Continue)
            }

            // --- Visual Mode ---
            Action::EnterVisual(kind) => {
                if self.mode == Mode::Visual(kind) {
                    self.finish_visual_to_normal(editor);
                } else if let Mode::Visual(_) = self.mode {
                    self.mode = Mode::Visual(kind);
                    if let Some(ref mut vis) = self.visual {
                        vis.kind = kind;
                        vis.block_want_eol = false;
                    }
                } else {
                    self.mode = Mode::Visual(kind);
                    self.visual = Some(VisualState {
                        kind,
                        anchor: editor.cursor(),
                        block_want_eol: false,
                    });
                }
                Ok(DispatchOutcome::Continue)
            }
            Action::ExitVisual => {
                self.finish_visual_to_normal(editor);
                Ok(DispatchOutcome::Continue)
            }
            Action::VisualSwapEnd {
                horizontal_only_in_block,
            } => {
                self.execute_visual_swap_end(editor, horizontal_only_in_block);
                Ok(DispatchOutcome::Continue)
            }
            Action::VisualBlockInsert { after } => {
                self.enter_visual_block_insert(editor, after)?;
                Ok(DispatchOutcome::Continue)
            }
            Action::ReselectVisual => {
                if let Some(last) = self.last_visual {
                    let max_char = editor.active_buffer().len_chars();
                    let anchor = CharIdx(last.anchor.0.min(max_char));
                    let cursor = CharIdx(last.cursor.0.min(max_char));
                    editor.set_cursor(cursor);
                    if last.kind != VisualKind::Line {
                        clamp_cursor_to_normal_grapheme(editor);
                    }
                    self.mode = Mode::Visual(last.kind);
                    self.visual = Some(VisualState {
                        kind: last.kind,
                        anchor,
                        block_want_eol: last.block_want_eol,
                    });
                }
                Ok(DispatchOutcome::Continue)
            }

            // --- Marks, JumpList, ChangeList, Macros ---
            Action::SetMark(name) => {
                if !editor.set_mark(name) {
                    self.status_message = Some(format!("invalid mark name: '{name}'"));
                }
                Ok(DispatchOutcome::Continue)
            }
            Action::JumpBack(count) => {
                for _ in 0..count.max(1) {
                    if !editor.jump_back()? {
                        break;
                    }
                }
                clamp_cursor_to_normal_grapheme(editor);
                Ok(DispatchOutcome::Continue)
            }
            Action::JumpForward(count) => {
                for _ in 0..count.max(1) {
                    if !editor.jump_forward()? {
                        break;
                    }
                }
                clamp_cursor_to_normal_grapheme(editor);
                Ok(DispatchOutcome::Continue)
            }
            Action::ChangeListOlder(count) => {
                let bid = editor.active_buffer_id();
                let mut target_pt = None;
                if let Some(buf) = editor.buffer_mut(bid) {
                    for _ in 0..count.max(1) {
                        if let Some(pt) = buf.changelist_mut().step_older() {
                            target_pt = Some(pt);
                        } else {
                            break;
                        }
                    }
                }
                if let Some(pt) = target_pt {
                    let char_idx = editor.active_buffer().point_to_char(pt);
                    editor.set_cursor(char_idx);
                    clamp_cursor_to_normal_grapheme(editor);
                }
                Ok(DispatchOutcome::Continue)
            }
            Action::ChangeListNewer(count) => {
                let bid = editor.active_buffer_id();
                let mut target_pt = None;
                if let Some(buf) = editor.buffer_mut(bid) {
                    for _ in 0..count.max(1) {
                        if let Some(pt) = buf.changelist_mut().step_newer() {
                            target_pt = Some(pt);
                        } else {
                            break;
                        }
                    }
                }
                if let Some(pt) = target_pt {
                    let char_idx = editor.active_buffer().point_to_char(pt);
                    editor.set_cursor(char_idx);
                    clamp_cursor_to_normal_grapheme(editor);
                }
                Ok(DispatchOutcome::Continue)
            }
            Action::StartMacroRecord(reg) => {
                self.macro_recorder.start_recording(reg)?;
                Ok(DispatchOutcome::Continue)
            }
            Action::StopMacroRecord => {
                self.macro_recorder.stop_recording(editor);
                Ok(DispatchOutcome::Continue)
            }
            Action::PlayMacro { reg, count } => self.execute_play_macro(reg, count.max(1), editor),

            // --- Splits, Tabs, Quickfix, Diff ---
            Action::SplitWindow { axis, path } => {
                self.exit_visual_on_focus_change();
                let place_second = match axis {
                    SplitAxis::Horizontal => editor.splitbelow(),
                    SplitAxis::Vertical => editor.splitright(),
                };
                editor.split_active(axis, place_second);
                if let Some(p) = path {
                    editor.open_file(Path::new(&p))?;
                }
                Ok(DispatchOutcome::Continue)
            }
            Action::CloseWindow => {
                self.exit_visual_on_focus_change();
                editor.close_active_window().map_err(map_layout_error)?;
                Ok(DispatchOutcome::Continue)
            }
            Action::OnlyWindow => {
                self.exit_visual_on_focus_change();
                editor.only_active_window();
                Ok(DispatchOutcome::Continue)
            }
            Action::CycleWindow { forward, count } => {
                self.exit_visual_on_focus_change();
                for _ in 0..count.max(1) {
                    if editor.focus_window_cycle(forward).is_none() {
                        break;
                    }
                }
                Ok(DispatchOutcome::Continue)
            }
            Action::ResizeWindow {
                axis,
                delta_permille,
            } => {
                editor.resize_active_window(axis, delta_permille);
                Ok(DispatchOutcome::Continue)
            }
            Action::EqualizeWindows => {
                editor.equalize_windows();
                Ok(DispatchOutcome::Continue)
            }
            Action::NextTab(count) => {
                self.exit_visual_on_focus_change();
                for _ in 0..count.max(1) {
                    editor.next_tab();
                }
                Ok(DispatchOutcome::Continue)
            }
            Action::PrevTab(count) => {
                self.exit_visual_on_focus_change();
                for _ in 0..count.max(1) {
                    editor.prev_tab();
                }
                Ok(DispatchOutcome::Continue)
            }
            Action::JumpDiffHunk { forward, count } => {
                editor.jump_diff_hunk(forward, count.max(1));
                Ok(DispatchOutcome::Continue)
            }
            Action::QuickfixSelectCurrent => self.execute_quickfix_select_current(editor),

            // --- Command / Ex / Lifecycle ---
            Action::EnterCommand => {
                self.mode = Mode::Command;
                self.cmdline_kind = CmdlineKind::Ex;
                self.cmdline.clear();
                self.cmdline_cursor = 0;
                self.history_cursor = None;
                self.history_draft.clear();
                self.status_message = None;
                editor.set_substitute_preview(None);
                Ok(DispatchOutcome::Continue)
            }
            Action::CommandInput(ch) => {
                if self.mode == Mode::Command && !ch.is_control() {
                    let pos = self.cmdline_cursor.min(self.cmdline.len());
                    self.cmdline.insert(pos, ch);
                    self.cmdline_cursor = pos + ch.len_utf8();
                    self.history_cursor = None;
                    self.on_cmdline_changed(editor);
                }
                Ok(DispatchOutcome::Continue)
            }
            Action::CommandBackspace => {
                if self.mode == Mode::Command {
                    if self.cmdline.is_empty() && self.cmdline_cursor == 0 {
                        self.cancel_command_mode(editor);
                    } else if self.cmdline_cursor > 0 {
                        let cursor = self.cmdline_cursor.min(self.cmdline.len());
                        if let Some((prev_idx, _)) =
                            self.cmdline[..cursor].char_indices().next_back()
                        {
                            self.cmdline.remove(prev_idx);
                            self.cmdline_cursor = prev_idx;
                            self.history_cursor = None;
                            self.on_cmdline_changed(editor);
                        }
                    }
                }
                Ok(DispatchOutcome::Continue)
            }
            Action::CommandHistory { older } => {
                if self.mode == Mode::Command {
                    self.step_cmdline_history(older, editor);
                }
                Ok(DispatchOutcome::Continue)
            }
            Action::SubmitCommand => self.submit_command_mode(editor),
            Action::CancelCommand => {
                self.cancel_command_mode(editor);
                Ok(DispatchOutcome::Continue)
            }
            Action::ConfirmKey(key) => self.handle_confirm_key_action(key, editor),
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
            Action::FocusWindow(dir) => {
                self.exit_visual_on_focus_change();
                let area = editor.last_layout_area();
                let nav_dir = match dir {
                    Direction::Left => NavDirection::Left,
                    Direction::Down => NavDirection::Down,
                    Direction::Up => NavDirection::Up,
                    Direction::Right => NavDirection::Right,
                };
                editor.focus_window_direction(nav_dir, area);
                Ok(DispatchOutcome::FocusWindow(dir))
            }
            Action::Suspend => Ok(DispatchOutcome::Suspend),
            Action::RunEx(cmd) => self.execute_ex_command(cmd, editor),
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
        }
    }

    fn apply_motion_action(
        &mut self,
        kind: MotionKind,
        count: usize,
        editor: &mut EditorState,
        allow_eol: bool,
        vkind: Option<VisualKind>,
    ) {
        let _ = execute_motion(
            kind,
            count,
            editor,
            &mut self.motion_state,
            allow_eol,
            vkind,
        );
        if self.mode == Mode::Insert {
            self.pending_autoindent_row = None;
        }
        if vkind == Some(VisualKind::Block)
            && let Some(ref mut vis) = self.visual
        {
            match kind {
                MotionKind::LineEnd | MotionKind::VisualLineEnd => {
                    vis.block_want_eol = true;
                }
                MotionKind::Down
                | MotionKind::Up
                | MotionKind::VisualLineDown
                | MotionKind::VisualLineUp
                | MotionKind::BufferStart(_)
                | MotionKind::BufferEnd(_) => {}
                _ => {
                    vis.block_want_eol = false;
                }
            }
        }
    }

    fn finish_visual_to_normal(&mut self, editor: &mut EditorState) {
        if let Some(vis) = self.visual.take() {
            let cur = editor.cursor();
            self.last_visual = Some(LastVisualState {
                kind: vis.kind,
                anchor: vis.anchor,
                cursor: cur,
                block_want_eol: vis.block_want_eol,
            });
            record_visual_marks(editor, vis.anchor, cur);
        }
        self.mode = Mode::Normal;
        clamp_cursor_to_normal_grapheme(editor);
    }

    fn select_visual_text_object(
        &mut self,
        spec: TextObjectSpec,
        count: usize,
        editor: &mut EditorState,
    ) {
        if let TextObjectKind::Ai { id, search } = spec.kind {
            self.select_visual_ai_object(id, spec.inner, search, count, editor);
            return;
        }
        let Some(range) = resolve_text_object(
            spec,
            count,
            self.ai_n_lines(),
            editor.active_buffer(),
            editor.cursor(),
        ) else {
            return;
        };
        let buf = editor.active_buffer();
        let (start, end) = match range.shape {
            RangeShape::Linewise => {
                let s = CharIdx(buf.rope().line_to_char(range.start_row));
                let e_col = line_content_char_len(buf, range.end_row);
                let lg = LineGraphemes::for_line(buf, range.end_row);
                let e = if e_col == 0 {
                    CharIdx(buf.rope().line_to_char(range.end_row))
                } else {
                    CharIdx(
                        buf.rope().line_to_char(range.end_row)
                            + lg.grapheme_char_start(lg.max_normal_grapheme()),
                    )
                };
                (s, e)
            }
            RangeShape::Charwise => {
                let s = range.start;
                let e = if range.end > range.start {
                    let (r, c) = char_idx_to_row_char_col(buf, CharIdx(range.end.0 - 1));
                    let lg = LineGraphemes::for_line(buf, r);
                    let g = lg.char_col_to_grapheme(c).min(lg.max_normal_grapheme());
                    CharIdx(buf.rope().line_to_char(r) + lg.grapheme_char_start(g))
                } else {
                    range.start
                };
                (s, e)
            }
        };
        if let Some(ref mut vis) = self.visual {
            vis.anchor = start;
            vis.block_want_eol = false;
        }
        editor.set_cursor(end);
    }

    /// `mini.ai` in Visual mode: the selection is the reference region, so
    /// repeating `a(`/`i(` grows it. No region leaves Visual mode.
    fn select_visual_ai_object(
        &mut self,
        id: char,
        inner: bool,
        search: AiSearch,
        count: usize,
        editor: &mut EditorState,
    ) {
        let Some(vis) = self.visual.as_ref() else {
            return;
        };
        let cur = editor.cursor();
        let (from, to) = if vis.anchor <= cur {
            (vis.anchor, cur)
        } else {
            (cur, vis.anchor)
        };
        let range = motions::resolve_ai_object(
            editor.active_buffer(),
            id,
            inner,
            search,
            count,
            self.ai_n_lines(),
            (from, Some(to)),
        );
        let Some(range) = range else {
            self.finish_visual_to_normal(editor);
            return;
        };
        let end = if range.end > range.start {
            CharIdx(range.end.0 - 1)
        } else {
            range.start
        };
        if let Some(ref mut vis) = self.visual {
            vis.anchor = range.start;
            vis.block_want_eol = false;
        }
        editor.set_cursor(end);
    }

    /// `mini.ai` search range when `ai` textobjects are on.
    fn ai_n_lines(&self) -> usize {
        self.motion_state
            .ai_n_lines
            .unwrap_or(motions::DEFAULT_AI_N_LINES)
    }

    /// `sa{motion}`: the operator resolved its target; now wait for the
    /// surrounding char instead of applying it.
    fn take_surround_add_target(&mut self, actions: Vec<Action>) -> Vec<Action> {
        let mut out = Vec::with_capacity(actions.len());
        for action in actions {
            match action {
                Action::ApplyOperator {
                    op: OperatorKind::Hook(ref id),
                    target,
                    ..
                } if id.as_str() == grammar::SURROUND_ADD_HOOK => {
                    self.grammar.surround_add = Some(target);
                    self.grammar.literal_arg = Some(grammar::LiteralArg::SurroundAddChar);
                }
                other => out.push(other),
            }
        }
        out
    }

    /// `s` waits for `a`/`d`/`r` when `mini.surround` keys are on.
    fn is_surround_prefix(&self, key: KeyPress) -> bool {
        self.grammar.surround
            && key == KeyPress::char('s')
            && self.grammar.pending_op.is_none()
            && matches!(self.mode, Mode::Normal | Mode::Visual(_))
    }

    /// Turns `mini.surround` keys (`sa`, `sd`, `sr`) on (`Some(n_lines)`) or off.
    pub fn set_surround(&mut self, n_lines: Option<usize>) {
        self.grammar.surround = n_lines.is_some();
        self.surround_n_lines = n_lines.unwrap_or(DEFAULT_SURROUND_N_LINES);
    }

    /// Turns Insert-mode auto pairs (`nvim-autopairs` defaults) on or off.
    pub const fn set_autopairs(&mut self, enabled: bool) {
        self.autopairs = enabled;
    }

    /// Cursor line, byte column and filetype when auto pairs apply now.
    /// Like the plugin, they stay off while a macro records or runs.
    fn autopairs_context(&self, editor: &EditorState) -> Option<(String, usize, String)> {
        if !self.autopairs
            || self.mode != Mode::Insert
            || self.macro_recorder.is_recording()
            || self.macro_recorder.is_replaying()
            || matches!(
                self.active_insert_kind,
                Some(ActiveInsertKind::BlockInsert(_))
            )
        {
            return None;
        }
        let (row, char_col) = cursor_row_char_col(editor);
        let buf = editor.active_buffer();
        let content = line_content_char_len(buf, row);
        let line: String = buf.rope().line(row).chars().take(content).collect();
        let byte_col = line
            .char_indices()
            .nth(char_col)
            .map_or(line.len(), |(b, _)| b);
        Some((line, byte_col, editor.active_filetype().unwrap_or_default()))
    }

    /// Starts a new undo step inside the Insert session (`<C-g>u`).
    fn break_insert_undo(&mut self, editor: &mut EditorState) {
        if self.insert_undo_group.is_some() && !self.replaying_dot {
            self.insert_undo_group = Some(editor.next_active_undo_group_id());
        }
    }

    /// Moves the cursor `n` characters right (or left) along the current line.
    fn shift_insert_cursor(editor: &mut EditorState, right: bool, n: usize) {
        let (row, col) = cursor_row_char_col(editor);
        let col = if right {
            col + n
        } else {
            col.saturating_sub(n)
        };
        set_cursor_row_char_col(editor, row, col);
    }

    /// Types `ch` through the auto pairs rules; `false` when no rule applied.
    fn autopairs_char(&mut self, ch: char, editor: &mut EditorState) -> Result<bool, ModalError> {
        let Some((line, col, ft)) = self.autopairs_context(editor) else {
            return Ok(false);
        };
        match autopairs::on_char(&line, col, ch, &ft) {
            autopairs::CharEdit::Plain => return Ok(false),
            autopairs::CharEdit::MoveRight(n) => {
                Self::shift_insert_cursor(editor, true, n);
                self.motion_state.curswant = None;
            }
            autopairs::CharEdit::Pair {
                text,
                back,
                break_undo,
            } => {
                if break_undo {
                    self.break_insert_undo(editor);
                }
                self.insert_text(&text, editor)?;
                Self::shift_insert_cursor(editor, false, back);
                if break_undo {
                    self.break_insert_undo(editor);
                }
            }
            autopairs::CharEdit::AfterQuote { end_pair, at } => {
                let mut buf = [0u8; 4];
                self.insert_text(ch.encode_utf8(&mut buf), editor)?;
                let gid = self.ensure_insert_undo_group(editor);
                let (row, _) = cursor_row_char_col(editor);
                let cursor = editor.cursor();
                let rope = editor.active_buffer().rope();
                let byte = rope.line_to_byte(row) + at;
                let cs =
                    ChangeSet::single(Edit::new(ByteIdx(byte), ByteIdx(byte), end_pair), rope)?;
                let tx = Transaction::new(
                    cs,
                    Some(cursor),
                    Some(cursor),
                    Some(gid),
                    TxOrigin::InsertGroup,
                );
                editor.commit_active(tx)?;
            }
        }
        if !self.replaying_dot {
            self.active_insert_text.push(ch);
        }
        Ok(true)
    }

    /// `<BS>` between a pair deletes both halves; `false` when not in a pair.
    fn autopairs_backspace(&mut self, editor: &mut EditorState) -> Result<bool, ModalError> {
        let Some((line, col, ft)) = self.autopairs_context(editor) else {
            return Ok(false);
        };
        let Some((before, after)) = autopairs::on_backspace(&line, col, &ft) else {
            return Ok(false);
        };
        let gid = self.ensure_insert_undo_group(editor);
        let cursor = editor.cursor();
        let rope = editor.active_buffer().rope();
        let start = cursor.0.saturating_sub(before);
        let end = (cursor.0 + after).min(rope.len_chars());
        let cs = ChangeSet::single(
            Edit::new(
                ByteIdx(rope.char_to_byte(start)),
                ByteIdx(rope.char_to_byte(end)),
                "",
            ),
            rope,
        )?;
        let tx = Transaction::new(
            cs,
            Some(cursor),
            Some(CharIdx(start)),
            Some(gid),
            TxOrigin::InsertGroup,
        );
        editor.commit_active(tx)?;
        self.pending_autoindent_row = None;
        self.motion_state.curswant = None;
        if !self.replaying_dot {
            let _ = self.active_insert_text.pop();
        }
        Ok(true)
    }

    /// `<CR>` between a pair opens an indented line between both halves.
    fn autopairs_enter(&mut self, editor: &mut EditorState) -> Result<bool, ModalError> {
        let Some((line, col, ft)) = self.autopairs_context(editor) else {
            return Ok(false);
        };
        let Some(opens_block) = autopairs::on_enter(&line, col, &ft) else {
            return Ok(false);
        };
        self.break_insert_undo(editor);
        let (row, _) = cursor_row_char_col(editor);
        let buf = editor.active_buffer();
        let indent = leading_indent_string(buf, row);
        let mut middle = indent.clone();
        if opens_block {
            let opts = buf.options();
            if opts.expandtab {
                let tabstop = editor.active_window().options.tabstop.max(1);
                let width = if opts.shiftwidth == 0 {
                    tabstop
                } else {
                    opts.shiftwidth
                };
                middle.push_str(&" ".repeat(usize::from(width)));
            } else {
                middle.push('\t');
            }
        }
        let middle_chars = middle.chars().count();
        self.insert_text(&format!("\n{middle}\n{indent}"), editor)?;
        set_cursor_row_char_col(editor, row + 1, middle_chars);
        self.pending_autoindent_row = (!middle.is_empty()).then_some(row + 1);
        if !self.replaying_dot {
            self.active_insert_text.push('\n');
        }
        Ok(true)
    }

    /// Runs a `mini.surround` action and records it for `.`.
    fn execute_surround(
        &mut self,
        action: Action,
        editor: &mut EditorState,
    ) -> Result<(), ModalError> {
        let done = match &action {
            Action::SurroundAdd { target, ch, count } => {
                self.surround_add(editor, target.clone(), *ch, *count)?
            }
            Action::SurroundDelete { ch, search, count } => {
                self.surround_change(editor, *ch, None, *search, *count)?
            }
            Action::SurroundReplace {
                input,
                output,
                search,
                count,
            } => self.surround_change(editor, *input, Some(*output), *search, *count)?,
            _ => false,
        };
        if done && !self.replaying_dot {
            // A Visual `sa` repeats on the same-size text, like Vim's `.` after Visual ops.
            self.last_change = Some(RepeatableEdit::Surround(Box::new(action)));
        }
        Ok(())
    }

    fn surround_add(
        &mut self,
        editor: &mut EditorState,
        target: OperatorTarget,
        ch: char,
        count: usize,
    ) -> Result<bool, ModalError> {
        let Some((left, right)) = ai::surround_output(ch) else {
            self.finish_visual_to_normal_if_active(editor);
            self.status_message = Some(format!(
                "Surrounding '{ch}' asks for text, which Ruvi does not support yet."
            ));
            return Ok(false);
        };
        let (left, right) = (left.repeat(count), right.repeat(count));
        // First and last char to surround, and whether the text was linewise.
        let (first, last, linewise) = match &target {
            OperatorTarget::VisualSelection => {
                let Some(vis) = self.visual.as_ref() else {
                    return Ok(false);
                };
                let cur = editor.cursor();
                let (a, b) = if vis.anchor <= cur {
                    (vis.anchor, cur)
                } else {
                    (cur, vis.anchor)
                };
                let linewise = vis.kind == VisualKind::Line;
                self.finish_visual_to_normal(editor);
                (a, b, linewise)
            }
            OperatorTarget::Motion { motion, count: mc } => {
                let Some(range) = resolve_motion_range(
                    *motion,
                    *mc,
                    &OperatorKind::Yank,
                    editor,
                    &mut self.motion_state,
                ) else {
                    return Ok(false);
                };
                let Some(last) = range
                    .end
                    .0
                    .checked_sub(1)
                    .filter(|_| range.end > range.start)
                else {
                    return Ok(false);
                };
                (
                    range.start,
                    CharIdx(last),
                    range.shape == RangeShape::Linewise,
                )
            }
            OperatorTarget::TextObject { spec, count: tc } => {
                let Some(range) = resolve_text_object(
                    *spec,
                    *tc,
                    self.ai_n_lines(),
                    editor.active_buffer(),
                    editor.cursor(),
                ) else {
                    return Ok(false);
                };
                let Some(last) = range
                    .end
                    .0
                    .checked_sub(1)
                    .filter(|_| range.end > range.start)
                else {
                    return Ok(false);
                };
                (
                    range.start,
                    CharIdx(last),
                    range.shape == RangeShape::Linewise,
                )
            }
            OperatorTarget::Linewise => return Ok(false),
        };
        let buf = editor.active_buffer();
        let rope = buf.rope();
        let (first_row, mut first_col) = motions::char_idx_to_row_char_col(buf, first);
        let (last_row, mut last_col) = motions::char_idx_to_row_char_col(buf, last);
        let first_len = line_content_char_len(buf, first_row);
        let last_len = line_content_char_len(buf, last_row);
        if linewise {
            // Like `mini.surround`: from the first non-blank to the last non-blank.
            let line = ai::line_content(buf, first_row);
            first_col = line.chars().take_while(|c| c.is_whitespace()).count();
            let line = ai::line_content(buf, last_row);
            let trimmed = line.trim_end().chars().count();
            last_col = trimmed.saturating_sub(1);
        }
        let first_col = first_col.min(first_len);
        // Insert after the last char; on a line break, after the line's last char.
        let after_last = if last_len == 0 {
            0
        } else {
            last_col.min(last_len - 1) + 1
        };
        let left_at = rope.line_to_char(first_row) + first_col;
        let right_at = rope.line_to_char(last_row) + after_last;
        let edits = vec![
            Edit::new(
                ByteIdx(rope.char_to_byte(left_at)),
                ByteIdx(rope.char_to_byte(left_at)),
                left.clone(),
            ),
            Edit::new(
                ByteIdx(rope.char_to_byte(right_at)),
                ByteIdx(rope.char_to_byte(right_at)),
                right,
            ),
        ];
        let cursor_after = CharIdx(left_at + left.chars().count());
        self.commit_surround_edits(editor, edits, cursor_after)?;
        Ok(true)
    }

    fn surround_change(
        &mut self,
        editor: &mut EditorState,
        input: char,
        output: Option<char>,
        search: AiSearch,
        count: usize,
    ) -> Result<bool, ModalError> {
        let new_parts = match output {
            Some(ch) => {
                let Some(parts) = ai::surround_output(ch) else {
                    self.status_message = Some(format!(
                        "Surrounding '{ch}' asks for text, which Ruvi does not support yet."
                    ));
                    return Ok(false);
                };
                parts
            }
            None => (String::new(), String::new()),
        };
        let buf = editor.active_buffer();
        let cursor = motions::char_to_ai_pos(buf, editor.cursor());
        let Some(found) =
            ai::find_surrounding(buf, input, search, count, self.surround_n_lines, cursor)
        else {
            let method = match search {
                AiSearch::Next => "next",
                AiSearch::Prev => "prev",
                AiSearch::Cover | AiSearch::CoverOrNext => "cover",
            };
            let times = if count > 1 {
                count.to_string()
            } else {
                String::new()
            };
            self.status_message = Some(format!(
                "No surrounding \"{times}{input}\" found within {} lines and `search_method = '{method}'`.",
                self.surround_n_lines
            ));
            return Ok(false);
        };
        let rope = buf.rope();
        let range = |r: ai::AiRegion| {
            let start = motions::ai_pos_to_char(buf, r.from, false);
            let end =
                r.to.map_or(start, |t| motions::ai_pos_to_char(buf, t, true));
            (rope.char_to_byte(start.0), rope.char_to_byte(end.0), start)
        };
        let (ls, le, left_start) = range(found.left);
        let (rs, re, _) = range(found.right);
        let edits = vec![
            Edit::new(ByteIdx(ls), ByteIdx(le), new_parts.0.clone()),
            Edit::new(ByteIdx(rs), ByteIdx(re), new_parts.1),
        ];
        let cursor_after = CharIdx(left_start.0 + new_parts.0.chars().count());
        self.commit_surround_edits(editor, edits, cursor_after)?;
        Ok(true)
    }

    fn commit_surround_edits(
        &mut self,
        editor: &mut EditorState,
        edits: Vec<Edit>,
        cursor_after: CharIdx,
    ) -> Result<(), ModalError> {
        let orig_cursor = editor.cursor();
        let cs = ChangeSet::from_edits(edits, editor.active_buffer().rope())?;
        let tx = Transaction::new(
            cs,
            Some(orig_cursor),
            Some(cursor_after),
            None,
            TxOrigin::User,
        );
        editor.commit_active(tx)?;
        editor.set_cursor(cursor_after);
        clamp_cursor_to_normal_grapheme(editor);
        Ok(())
    }

    fn finish_visual_to_normal_if_active(&mut self, editor: &mut EditorState) {
        if self.visual.is_some() {
            self.finish_visual_to_normal(editor);
        }
    }

    /// Turns `mini.ai` textobjects on (`Some(n_lines)`) or off (`None`, Vim objects).
    pub fn set_ai_textobjects(&mut self, n_lines: Option<usize>) {
        self.motion_state.ai_n_lines = n_lines;
        self.grammar.ai_textobjects = n_lines.is_some();
    }

    fn execute_visual_swap_end(
        &mut self,
        editor: &mut EditorState,
        horizontal_only_in_block: bool,
    ) {
        let Some(ref mut vis) = self.visual else {
            return;
        };
        let cur = editor.cursor();
        if vis.kind == VisualKind::Block && horizontal_only_in_block {
            let buf = editor.active_buffer();
            let tabstop = editor.active_window().options.tabstop;
            let (a_row, a_ccol) = char_idx_to_row_char_col(buf, vis.anchor);
            let (c_row, c_ccol) = char_idx_to_row_char_col(buf, cur);
            let a_lg = LineGraphemes::for_line(buf, a_row);
            let c_lg = LineGraphemes::for_line(buf, c_row);
            let a_g = a_lg
                .char_col_to_grapheme(a_ccol)
                .min(a_lg.max_normal_grapheme());
            let c_g = c_lg
                .char_col_to_grapheme(c_ccol)
                .min(c_lg.max_normal_grapheme());
            let (a_dcol, _) = a_lg.grapheme_display_bounds(a_g, tabstop);
            let (c_dcol, _) = c_lg.grapheme_display_bounds(c_g, tabstop);

            let new_a_g = a_lg.display_col_to_grapheme(c_dcol, tabstop);
            let new_c_g = c_lg.display_col_to_grapheme(a_dcol, tabstop);
            let new_anchor =
                CharIdx(buf.rope().line_to_char(a_row) + a_lg.grapheme_to_char_col(new_a_g, false));
            let new_cur =
                CharIdx(buf.rope().line_to_char(c_row) + c_lg.grapheme_to_char_col(new_c_g, false));
            vis.anchor = new_anchor;
            editor.set_cursor(new_cur);
        } else {
            let old_anchor = vis.anchor;
            vis.anchor = cur;
            editor.set_cursor(old_anchor);
        }
    }

    fn enter_visual_block_insert(
        &mut self,
        editor: &mut EditorState,
        after: bool,
    ) -> Result<(), ModalError> {
        let Some(vis) = self.visual.take() else {
            return Ok(());
        };
        let buf = editor.active_buffer();
        let tabstop = editor.active_window().options.tabstop;
        let geom = compute_block_geometry(
            buf,
            vis.anchor,
            editor.cursor(),
            vis.block_want_eol,
            tabstop,
        );
        record_visual_marks(editor, vis.anchor, editor.cursor());
        self.last_visual = Some(LastVisualState {
            kind: VisualKind::Block,
            anchor: vis.anchor,
            cursor: editor.cursor(),
            block_want_eol: vis.block_want_eol,
        });

        let gid = editor.next_active_undo_group_id();
        self.mode = Mode::Insert;
        self.insert_undo_group = Some(gid);
        self.pending_autoindent_row = None;
        self.status_message = None;
        self.motion_state.curswant = None;

        // Position cursor on `geom.min_row`:
        let orig_cursor = editor.cursor();
        let anchor_char_on_min_row = if after {
            if geom.want_eol {
                let col = line_content_char_len(editor.active_buffer(), geom.min_row);
                set_cursor_row_char_col(editor, geom.min_row, col);
                col
            } else {
                let target_dcol = geom.max_dcol + 1;
                let line_w = LineGraphemes::for_line(editor.active_buffer(), geom.min_row)
                    .total_display_width(tabstop);
                if line_w < target_dcol {
                    // Pad min_row with spaces so cursor visibly sits at `max_dcol + 1`
                    let pad = " ".repeat(target_dcol - line_w);
                    let buf = editor.active_buffer();
                    let line_start = buf.rope().line_to_char(geom.min_row);
                    let content_len = line_content_char_len(buf, geom.min_row);
                    let ins_char = line_start + content_len;
                    let ins_byte = buf.rope().char_to_byte(ins_char);
                    let new_cur = CharIdx(ins_char + pad.chars().count());
                    let cs = ChangeSet::single(
                        Edit::new(ByteIdx(ins_byte), ByteIdx(ins_byte), pad),
                        buf.rope(),
                    )?;
                    let tx = Transaction::new(
                        cs,
                        Some(orig_cursor),
                        Some(new_cur),
                        Some(gid),
                        TxOrigin::InsertGroup,
                    );
                    editor.commit_active(tx)?;
                    content_len + (target_dcol - line_w)
                } else {
                    let lg = LineGraphemes::for_line(editor.active_buffer(), geom.min_row);
                    let col = display_col_to_insert_char_col(&lg, target_dcol, tabstop);
                    let pos =
                        CharIdx(editor.active_buffer().rope().line_to_char(geom.min_row) + col);
                    editor.set_cursor(pos);
                    col
                }
            }
        } else {
            let lg = LineGraphemes::for_line(editor.active_buffer(), geom.min_row);
            let col = display_col_to_insert_char_col(&lg, geom.min_dcol, tabstop);
            let pos = CharIdx(editor.active_buffer().rope().line_to_char(geom.min_row) + col);
            editor.set_cursor(pos);
            col
        };

        self.active_insert_keys.clear();
        self.active_insert_text.clear();
        self.active_insert_kind = Some(ActiveInsertKind::BlockInsert(BlockInsertSession {
            min_row: geom.min_row,
            max_row: geom.max_row,
            min_dcol: geom.min_dcol,
            max_dcol: geom.max_dcol,
            after,
            want_eol: geom.want_eol,
            anchor_char_on_min_row,
            is_change: false,
            keys: Vec::new(),
        }));
        Ok(())
    }

    fn execute_apply_operator(
        &mut self,
        editor: &mut EditorState,
        op: OperatorKind,
        register: Option<RegisterName>,
        count: usize,
        target: OperatorTarget,
    ) -> Result<(), ModalError> {
        // Visual selection operator
        if matches!(target, OperatorTarget::VisualSelection) {
            return self.execute_visual_operator(editor, op, register, count);
        }

        let range = match &target {
            OperatorTarget::Linewise => {
                let (row, _) = cursor_row_char_col(editor);
                let last_row = editor.active_buffer().len_lines().max(1) - 1;
                let end = motions::step_rows_over_folds(
                    editor,
                    row,
                    count.saturating_sub(1) as isize,
                    last_row,
                );
                Some(linewise_range(editor.active_buffer(), row, end))
            }
            OperatorTarget::Motion { motion, count: mc } => {
                resolve_motion_range(*motion, *mc, &op, editor, &mut self.motion_state)
            }
            OperatorTarget::TextObject { spec, count: tc } => {
                let n_lines = self.ai_n_lines();
                let range = resolve_text_object(
                    *spec,
                    *tc,
                    n_lines,
                    editor.active_buffer(),
                    editor.cursor(),
                );
                // `mini.ai`: an empty region only makes sense for `c` and `d`.
                if let Some(r) = range
                    && r.start == r.end
                    && matches!(spec.kind, TextObjectKind::Ai { .. })
                    && !matches!(op, OperatorKind::Change | OperatorKind::Delete)
                {
                    self.status_message =
                        Some("Textobject region is empty. Nothing is done.".to_owned());
                    return Ok(());
                }
                // `d` on an empty `mini.ai` region deletes nothing but moves inside it.
                if let Some(r) = range
                    && r.start == r.end
                    && matches!(spec.kind, TextObjectKind::Ai { .. })
                    && op == OperatorKind::Delete
                {
                    editor.set_cursor(r.start);
                    return Ok(());
                }
                range
            }
            OperatorTarget::VisualSelection => unreachable!(),
        };

        let Some(range) = range else {
            return Ok(());
        };
        let range = motions::extend_range_over_folds(editor, range);

        self.apply_resolved_range_operator(editor, op, register, count, Some(target), range)
    }

    fn apply_resolved_range_operator(
        &mut self,
        editor: &mut EditorState,
        op: OperatorKind,
        register: Option<RegisterName>,
        count: usize,
        target: Option<OperatorTarget>,
        range: ResolvedRange,
    ) -> Result<(), ModalError> {
        if let OperatorKind::Hook(hook_id) = &op {
            let Some(hook) = self.operator_hooks.get(hook_id).cloned() else {
                return Err(ModalError::HookError(format!(
                    "unregistered operator hook: {}",
                    hook_id.as_str()
                )));
            };
            let reg_char = register.and_then(|r| match r {
                RegisterName::Named(c) => Some(c),
                _ => None,
            });
            let mut ctx = OperatorContext {
                buffer_id: editor.active_buffer_id(),
                editor,
                range: Some((range.start, range.end)),
                count,
                register: reg_char,
            };
            hook.execute(&mut ctx)?;
            return Ok(());
        }

        match op {
            OperatorKind::Yank => {
                self.yank_resolved_range(editor, register, range);
                if range.shape == RangeShape::Linewise {
                    let row = range.start_row;
                    let (cur_row, cur_col) = cursor_row_char_col(editor);
                    if cur_row != row {
                        set_cursor_row_char_col(editor, row, cur_col);
                    }
                } else {
                    editor.set_cursor(range.start);
                    clamp_cursor_to_normal_grapheme(editor);
                }
            }
            OperatorKind::Delete => {
                self.delete_resolved_range(editor, register, range)?;
                if !self.replaying_dot
                    && let Some(t) = target
                {
                    self.last_change = Some(RepeatableEdit::NormalOperator {
                        op: OperatorKind::Delete,
                        register,
                        count,
                        target: t,
                    });
                }
            }
            OperatorKind::Change => {
                if let Some(t) = target {
                    self.change_resolved_range(editor, register, range, t, count)?;
                } else {
                    self.delete_resolved_range(editor, register, range)?;
                    self.enter_insert_after_change(editor)?;
                }
            }
            OperatorKind::Indent => {
                self.shift_lines(editor, range.start_row, range.end_row, true, count)?;
                if !self.replaying_dot
                    && let Some(t) = target
                {
                    self.last_change = Some(RepeatableEdit::NormalOperator {
                        op: OperatorKind::Indent,
                        register,
                        count,
                        target: t,
                    });
                }
            }
            OperatorKind::Dedent => {
                self.shift_lines(editor, range.start_row, range.end_row, false, count)?;
                if !self.replaying_dot
                    && let Some(t) = target
                {
                    self.last_change = Some(RepeatableEdit::NormalOperator {
                        op: OperatorKind::Dedent,
                        register,
                        count,
                        target: t,
                    });
                }
            }
            OperatorKind::Hook(_) => unreachable!(),
        }
        Ok(())
    }

    fn enter_insert_after_change(&mut self, editor: &mut EditorState) -> Result<(), ModalError> {
        let gid = editor.next_active_undo_group_id();
        self.mode = Mode::Insert;
        self.insert_undo_group = Some(gid);
        self.pending_autoindent_row = None;
        self.status_message = None;
        self.motion_state.curswant = None;
        self.motion_state.visual_curswant = None;
        if !self.replaying_dot {
            self.active_insert_kind = None;
            self.active_insert_keys.clear();
            self.active_insert_text.clear();
        }
        Ok(())
    }

    fn execute_visual_operator(
        &mut self,
        editor: &mut EditorState,
        op: OperatorKind,
        register: Option<RegisterName>,
        count: usize,
    ) -> Result<(), ModalError> {
        let Some(vis) = self.visual.take() else {
            return Ok(());
        };
        let cur = editor.cursor();
        self.last_visual = Some(LastVisualState {
            kind: vis.kind,
            anchor: vis.anchor,
            cursor: cur,
            block_want_eol: vis.block_want_eol,
        });
        record_visual_marks(editor, vis.anchor, cur);
        self.mode = Mode::Normal;

        if vis.kind == VisualKind::Block {
            return self.execute_block_visual_operator(
                editor,
                op,
                register,
                count,
                vis.anchor,
                cur,
                vis.block_want_eol,
            );
        }

        let range = visual_linear_range(editor.active_buffer(), vis.kind, vis.anchor, cur);
        let row_span = range.end_row.saturating_sub(range.start_row);
        let col_span = range.end.0.saturating_sub(range.start.0);

        match op {
            OperatorKind::Yank => {
                self.yank_resolved_range(editor, register, range);
                if vis.kind == VisualKind::Line {
                    let lg = LineGraphemes::for_line(editor.active_buffer(), range.start_row);
                    let col = lg.grapheme_to_char_col(lg.first_non_blank_normal_grapheme(), false);
                    set_cursor_row_char_col(editor, range.start_row, col);
                } else {
                    editor.set_cursor(range.start);
                    clamp_cursor_to_normal_grapheme(editor);
                }
            }
            OperatorKind::Delete => {
                self.delete_resolved_range(editor, register, range)?;
                if !self.replaying_dot {
                    self.last_change = Some(RepeatableEdit::VisualEdit {
                        kind: vis.kind,
                        row_span,
                        col_span,
                        op: VisualRepeatOp::Delete,
                    });
                }
            }
            OperatorKind::Change => {
                self.delete_for_visual_change(editor, register, range)?;
                if !self.replaying_dot {
                    self.active_insert_kind = Some(ActiveInsertKind::VisualChange {
                        kind: vis.kind,
                        row_span,
                        col_span,
                    });
                    self.active_insert_keys.clear();
                    self.active_insert_text.clear();
                }
            }
            OperatorKind::Indent => {
                self.shift_lines(editor, range.start_row, range.end_row, true, count)?;
                if !self.replaying_dot {
                    self.last_change = Some(RepeatableEdit::VisualEdit {
                        kind: vis.kind,
                        row_span,
                        col_span,
                        op: VisualRepeatOp::Indent,
                    });
                }
            }
            OperatorKind::Dedent => {
                self.shift_lines(editor, range.start_row, range.end_row, false, count)?;
                if !self.replaying_dot {
                    self.last_change = Some(RepeatableEdit::VisualEdit {
                        kind: vis.kind,
                        row_span,
                        col_span,
                        op: VisualRepeatOp::Dedent,
                    });
                }
            }
            OperatorKind::Hook(hook_id) => {
                let Some(hook) = self.operator_hooks.get(&hook_id).cloned() else {
                    return Err(ModalError::HookError(format!(
                        "unregistered operator hook: {}",
                        hook_id.as_str()
                    )));
                };
                let mut ctx = OperatorContext {
                    buffer_id: editor.active_buffer_id(),
                    editor,
                    range: Some((range.start, range.end)),
                    count,
                    register: None,
                };
                hook.execute(&mut ctx)?;
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn execute_block_visual_operator(
        &mut self,
        editor: &mut EditorState,
        op: OperatorKind,
        register: Option<RegisterName>,
        count: usize,
        anchor: CharIdx,
        cursor: CharIdx,
        want_eol: bool,
    ) -> Result<(), ModalError> {
        let tabstop = editor.active_window().options.tabstop;
        let geom =
            compute_block_geometry(editor.active_buffer(), anchor, cursor, want_eol, tabstop);
        let row_span = geom.max_row.saturating_sub(geom.min_row);
        let col_span = geom.max_dcol.saturating_sub(geom.min_dcol) + 1;

        match op {
            OperatorKind::Yank => {
                let entry = extract_block_entry(editor.active_buffer(), &geom, tabstop);
                editor.yank_to_register(register, entry);
                if !self.macro_recorder.is_replaying() {
                    let buf = editor.active_buffer();
                    let rows = (geom.min_row..=geom.max_row)
                        .filter_map(|r| {
                            let lg = LineGraphemes::for_line(buf, r);
                            block_row_byte_span(&lg, geom.min_dcol, geom.max_dcol, tabstop)
                                .map(|span| (BufferRow(r), vec![span]))
                        })
                        .collect();
                    editor.flash_yank(rows);
                }
                let lg = LineGraphemes::for_line(editor.active_buffer(), geom.min_row);
                let g = lg.display_col_to_grapheme(geom.min_dcol, tabstop);
                let c = lg.grapheme_to_char_col(g, false);
                set_cursor_row_char_col(editor, geom.min_row, c);
                self.motion_state.curswant = Some(current_display_col(editor));
            }
            OperatorKind::Delete => {
                let entry = extract_block_entry(editor.active_buffer(), &geom, tabstop);
                self.delete_block(editor, &geom, tabstop, None)?;
                editor.delete_to_register(register, entry, geom.min_row < geom.max_row);
                if !self.replaying_dot {
                    self.last_change = Some(RepeatableEdit::VisualEdit {
                        kind: VisualKind::Block,
                        row_span,
                        col_span,
                        op: VisualRepeatOp::Delete,
                    });
                }
            }
            OperatorKind::Change => {
                let entry = extract_block_entry(editor.active_buffer(), &geom, tabstop);
                let gid = editor.next_active_undo_group_id();
                self.delete_block(editor, &geom, tabstop, Some(gid))?;
                editor.delete_to_register(register, entry, geom.min_row < geom.max_row);
                self.mode = Mode::Insert;
                self.insert_undo_group = Some(gid);
                self.pending_autoindent_row = None;
                let anchor_char = cursor_row_char_col(editor).1;
                self.active_insert_keys.clear();
                self.active_insert_text.clear();
                self.active_insert_kind = Some(ActiveInsertKind::BlockInsert(BlockInsertSession {
                    min_row: geom.min_row,
                    max_row: geom.max_row,
                    min_dcol: geom.min_dcol,
                    max_dcol: geom.max_dcol,
                    after: false,
                    want_eol: false,
                    anchor_char_on_min_row: anchor_char,
                    is_change: true,
                    keys: Vec::new(),
                }));
            }
            OperatorKind::Indent => {
                self.shift_lines(editor, geom.min_row, geom.max_row, true, count)?;
            }
            OperatorKind::Dedent => {
                self.shift_lines(editor, geom.min_row, geom.max_row, false, count)?;
            }
            OperatorKind::Hook(hook_id) => {
                let Some(hook) = self.operator_hooks.get(&hook_id).cloned() else {
                    return Err(ModalError::HookError(format!(
                        "unregistered operator hook: {}",
                        hook_id.as_str()
                    )));
                };
                let mut ctx = OperatorContext {
                    buffer_id: editor.active_buffer_id(),
                    editor,
                    range: Some((anchor.min(cursor), anchor.max(cursor))),
                    count,
                    register: None,
                };
                hook.execute(&mut ctx)?;
            }
        }
        Ok(())
    }

    fn yank_resolved_range(
        &self,
        editor: &mut EditorState,
        register: Option<RegisterName>,
        range: ResolvedRange,
    ) {
        let buf = editor.active_buffer();
        let rope = buf.rope();
        let mut text = rope
            .slice(range.start.0.min(rope.len_chars())..range.end.0.min(rope.len_chars()))
            .to_string();
        let kind = match range.shape {
            RangeShape::Linewise => {
                if !text.ends_with('\n') {
                    text.push('\n');
                }
                RegisterKind::Linewise
            }
            RangeShape::Charwise => RegisterKind::Charwise,
        };
        editor.yank_to_register(
            register,
            RegisterEntry {
                text,
                kind,
                block_width: None,
            },
        );
        // `vim.hl.on_yank()`: flash the yanked text, not during macros.
        if !self.macro_recorder.is_replaying() {
            editor.flash_yank_chars(range.start, range.end);
        }
    }

    fn delete_resolved_range(
        &mut self,
        editor: &mut EditorState,
        register: Option<RegisterName>,
        range: ResolvedRange,
    ) -> Result<(), ModalError> {
        let orig_cursor = editor.cursor();
        let (entry, start_byte, end_byte, new_cursor, is_multiline) = {
            let buf = editor.active_buffer();
            let rope = buf.rope();
            let s_char = range.start.0.min(rope.len_chars());
            let e_char = range.end.0.min(rope.len_chars());
            let mut text = rope.slice(s_char..e_char).to_string();
            let is_linewise = range.shape == RangeShape::Linewise;
            let is_multiline = is_linewise || text.contains('\n');
            if is_linewise && !text.ends_with('\n') {
                text.push('\n');
            }
            let entry = RegisterEntry {
                text,
                kind: if is_linewise {
                    RegisterKind::Linewise
                } else {
                    RegisterKind::Charwise
                },
                block_width: None,
            };

            let (sb, eb, new_cur) = if is_linewise {
                let total_lines = buf.len_lines().max(1);
                let sb = rope.line_to_byte(range.start_row);
                let eb = if range.end_row + 1 < total_lines {
                    rope.line_to_byte(range.end_row + 1)
                } else if range.start_row > 0 {
                    // Deleting trailing line(s) at EOF: also remove preceding newline
                    let prev_end = rope.line_to_char(range.start_row - 1)
                        + line_content_char_len(buf, range.start_row - 1);
                    let prev_end_b = rope.char_to_byte(prev_end);
                    return self.commit_delete_raw(
                        editor,
                        register,
                        entry,
                        prev_end_b,
                        rope.len_bytes(),
                        orig_cursor,
                        CharIdx(rope.line_to_char(range.start_row - 1)),
                        true,
                        true,
                    );
                } else {
                    rope.len_bytes()
                };
                (sb, eb, CharIdx(rope.line_to_char(range.start_row)))
            } else {
                (
                    rope.char_to_byte(s_char),
                    rope.char_to_byte(e_char),
                    CharIdx(s_char),
                )
            };
            (entry, sb, eb, new_cur, is_multiline)
        };

        self.commit_delete_raw(
            editor,
            register,
            entry,
            start_byte,
            end_byte,
            orig_cursor,
            new_cursor,
            is_multiline,
            range.shape == RangeShape::Linewise,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn commit_delete_raw(
        &mut self,
        editor: &mut EditorState,
        register: Option<RegisterName>,
        entry: RegisterEntry,
        start_byte: usize,
        end_byte: usize,
        orig_cursor: CharIdx,
        new_cursor: CharIdx,
        is_multiline: bool,
        move_to_first_non_blank: bool,
    ) -> Result<(), ModalError> {
        if start_byte < end_byte {
            let cs = ChangeSet::single(
                Edit::new(ByteIdx(start_byte), ByteIdx(end_byte), ""),
                editor.active_buffer().rope(),
            )?;
            let tx = Transaction::new(
                cs,
                Some(orig_cursor),
                Some(new_cursor),
                None,
                TxOrigin::User,
            );
            editor.commit_active(tx)?;
        }
        editor.delete_to_register(register, entry, is_multiline);
        if move_to_first_non_blank {
            let (r, _) = cursor_row_char_col(editor);
            let lg = LineGraphemes::for_line(editor.active_buffer(), r);
            let g = lg.first_non_blank_normal_grapheme();
            let c = lg.grapheme_to_char_col(g, false);
            set_cursor_row_char_col(editor, r, c);
        } else {
            clamp_cursor_to_normal_grapheme(editor);
        }
        Ok(())
    }

    fn delete_for_visual_change(
        &mut self,
        editor: &mut EditorState,
        register: Option<RegisterName>,
        range: ResolvedRange,
    ) -> Result<(), ModalError> {
        let gid = editor.next_active_undo_group_id();
        let orig_cursor = editor.cursor();
        let (entry, sb, eb, new_cur, is_multiline) = {
            let buf = editor.active_buffer();
            let rope = buf.rope();
            let s_char = range.start.0.min(rope.len_chars());
            let e_char = range.end.0.min(rope.len_chars());
            let mut text = rope.slice(s_char..e_char).to_string();
            let is_linewise = range.shape == RangeShape::Linewise;
            if is_linewise && !text.ends_with('\n') {
                text.push('\n');
            }
            let entry = RegisterEntry {
                text,
                kind: if is_linewise {
                    RegisterKind::Linewise
                } else {
                    RegisterKind::Charwise
                },
                block_width: None,
            };
            let (sb, eb, cur) = if is_linewise {
                let line_start = rope.line_to_char(range.start_row);
                let end_content =
                    rope.line_to_char(range.end_row) + line_content_char_len(buf, range.end_row);
                (
                    rope.char_to_byte(line_start),
                    rope.char_to_byte(end_content),
                    CharIdx(line_start),
                )
            } else {
                (
                    rope.char_to_byte(s_char),
                    rope.char_to_byte(e_char),
                    CharIdx(s_char),
                )
            };
            (entry, sb, eb, cur, is_linewise)
        };

        if sb < eb {
            let cs = ChangeSet::single(
                Edit::new(ByteIdx(sb), ByteIdx(eb), ""),
                editor.active_buffer().rope(),
            )?;
            let tx = Transaction::new(
                cs,
                Some(orig_cursor),
                Some(new_cur),
                Some(gid),
                TxOrigin::InsertGroup,
            );
            editor.commit_active(tx)?;
        } else {
            editor.set_cursor(new_cur);
        }
        editor.delete_to_register(register, entry, is_multiline);
        self.mode = Mode::Insert;
        self.insert_undo_group = Some(gid);
        self.pending_autoindent_row = None;
        self.motion_state.curswant = None;
        Ok(())
    }

    fn change_resolved_range(
        &mut self,
        editor: &mut EditorState,
        register: Option<RegisterName>,
        range: ResolvedRange,
        target: OperatorTarget,
        count: usize,
    ) -> Result<(), ModalError> {
        let gid = editor.next_active_undo_group_id();
        let orig_cursor = editor.cursor();

        if range.shape == RangeShape::Linewise {
            // `cc` / `c` + linewise motion: preserve indent on `start_row`, delete `start_row..=end_row` content
            let (entry, sb, eb, indent, new_cur) = {
                let buf = editor.active_buffer();
                let rope = buf.rope();
                let indent = leading_indent_string(buf, range.start_row);
                let mut text = rope
                    .slice(range.start.0.min(rope.len_chars())..range.end.0.min(rope.len_chars()))
                    .to_string();
                if !text.ends_with('\n') {
                    text.push('\n');
                }
                let entry = RegisterEntry {
                    text,
                    kind: RegisterKind::Linewise,
                    block_width: None,
                };
                let line_start = rope.line_to_char(range.start_row);
                let end_content =
                    rope.line_to_char(range.end_row) + line_content_char_len(buf, range.end_row);
                (
                    entry,
                    rope.char_to_byte(line_start),
                    rope.char_to_byte(end_content),
                    indent,
                    CharIdx(line_start),
                )
            };
            let indent_chars = indent.chars().count();
            let cs = ChangeSet::single(
                Edit::new(ByteIdx(sb), ByteIdx(eb), indent.clone()),
                editor.active_buffer().rope(),
            )?;
            let tx = Transaction::new(
                cs,
                Some(orig_cursor),
                Some(CharIdx(new_cur.0 + indent_chars)),
                Some(gid),
                TxOrigin::InsertGroup,
            );
            editor.commit_active(tx)?;
            editor.delete_to_register(register, entry, true);
            self.mode = Mode::Insert;
            self.insert_undo_group = Some(gid);
            self.pending_autoindent_row = if indent.is_empty() {
                None
            } else {
                Some(range.start_row)
            };
        } else {
            let (entry, sb, eb, new_cur, is_multi) = {
                let buf = editor.active_buffer();
                let rope = buf.rope();
                let s_char = range.start.0.min(rope.len_chars());
                let e_char = range.end.0.min(rope.len_chars());
                let text = rope.slice(s_char..e_char).to_string();
                let is_multi = text.contains('\n');
                let entry = RegisterEntry {
                    text,
                    kind: RegisterKind::Charwise,
                    block_width: None,
                };
                (
                    entry,
                    rope.char_to_byte(s_char),
                    rope.char_to_byte(e_char),
                    CharIdx(s_char),
                    is_multi,
                )
            };
            if sb < eb {
                let cs = ChangeSet::single(
                    Edit::new(ByteIdx(sb), ByteIdx(eb), ""),
                    editor.active_buffer().rope(),
                )?;
                let tx = Transaction::new(
                    cs,
                    Some(orig_cursor),
                    Some(new_cur),
                    Some(gid),
                    TxOrigin::InsertGroup,
                );
                editor.commit_active(tx)?;
            } else {
                editor.set_cursor(new_cur);
            }
            editor.delete_to_register(register, entry, is_multi);
            self.mode = Mode::Insert;
            self.insert_undo_group = Some(gid);
            self.pending_autoindent_row = None;
        }

        self.motion_state.curswant = None;
        if !self.replaying_dot {
            self.active_insert_keys.clear();
            self.active_insert_text.clear();
            self.active_insert_kind = Some(ActiveInsertKind::ChangeTarget {
                register,
                count,
                target,
            });
        }
        Ok(())
    }

    fn execute_substitute_chars(
        &mut self,
        editor: &mut EditorState,
        register: Option<RegisterName>,
        count: usize,
    ) -> Result<(), ModalError> {
        let gid = editor.next_active_undo_group_id();
        let orig_cursor = editor.cursor();
        let (row, cur_char_col) = cursor_row_char_col(editor);
        let buf = editor.active_buffer();
        let lg = LineGraphemes::for_line(buf, row);
        if !lg.is_empty() {
            let g_col = lg.char_col_to_grapheme(cur_char_col);
            if g_col < lg.len() {
                let del_count = count.min(lg.len() - g_col);
                let rope = buf.rope();
                let line_start_byte = rope.line_to_byte(row);
                let line_start_char = rope.line_to_char(row);
                let (sb, _) = lg.grapheme_byte_range(g_col);
                let (_, eb) = lg.grapheme_byte_range(g_col + del_count - 1);
                let start_byte = line_start_byte + sb;
                let end_byte = line_start_byte + eb;
                let s_char = line_start_char + lg.grapheme_char_start(g_col);
                let e_char = line_start_char + lg.grapheme_char_end(g_col + del_count - 1);
                let deleted = rope.slice(s_char..e_char).to_string();
                let cs =
                    ChangeSet::single(Edit::new(ByteIdx(start_byte), ByteIdx(end_byte), ""), rope)?;
                let tx = Transaction::new(
                    cs,
                    Some(orig_cursor),
                    Some(CharIdx(s_char)),
                    Some(gid),
                    TxOrigin::InsertGroup,
                );
                editor.commit_active(tx)?;
                editor.delete_to_register(
                    register,
                    RegisterEntry {
                        text: deleted,
                        kind: RegisterKind::Charwise,
                        block_width: None,
                    },
                    false,
                );
            }
        }
        self.mode = Mode::Insert;
        self.insert_undo_group = Some(gid);
        self.pending_autoindent_row = None;
        self.motion_state.curswant = None;
        if !self.replaying_dot {
            self.active_insert_keys.clear();
            self.active_insert_text.clear();
            self.active_insert_kind = Some(ActiveInsertKind::SubstituteChars { register, count });
        }
        Ok(())
    }

    fn execute_substitute_lines(
        &mut self,
        editor: &mut EditorState,
        register: Option<RegisterName>,
        count: usize,
    ) -> Result<(), ModalError> {
        let (row, _) = cursor_row_char_col(editor);
        let range = linewise_range(
            editor.active_buffer(),
            row,
            row.saturating_add(count.saturating_sub(1)),
        );
        self.change_resolved_range(editor, register, range, OperatorTarget::Linewise, count)?;
        if !self.replaying_dot {
            self.active_insert_kind = Some(ActiveInsertKind::SubstituteLines { register, count });
        }
        Ok(())
    }

    fn execute_replace_char(
        &mut self,
        editor: &mut EditorState,
        ch: char,
        count: usize,
    ) -> Result<(), ModalError> {
        if let Mode::Visual(vkind) = self.mode {
            let Some(vis) = self.visual.take() else {
                return Ok(());
            };
            let cur = editor.cursor();
            self.last_visual = Some(LastVisualState {
                kind: vis.kind,
                anchor: vis.anchor,
                cursor: cur,
                block_want_eol: vis.block_want_eol,
            });
            record_visual_marks(editor, vis.anchor, cur);
            self.mode = Mode::Normal;
            if vkind == VisualKind::Block {
                let tabstop = editor.active_window().options.tabstop;
                let geom = compute_block_geometry(
                    editor.active_buffer(),
                    vis.anchor,
                    cur,
                    vis.block_want_eol,
                    tabstop,
                );
                self.replace_block(editor, &geom, ch, tabstop)?;
                if !self.replaying_dot {
                    self.last_change = Some(RepeatableEdit::VisualEdit {
                        kind: VisualKind::Block,
                        row_span: geom.max_row.saturating_sub(geom.min_row),
                        col_span: geom.max_dcol.saturating_sub(geom.min_dcol) + 1,
                        op: VisualRepeatOp::ReplaceChar(ch),
                    });
                }
                return Ok(());
            }
            let range = visual_linear_range(editor.active_buffer(), vkind, vis.anchor, cur);
            self.replace_linear_range(editor, range, ch)?;
            if !self.replaying_dot {
                self.last_change = Some(RepeatableEdit::VisualEdit {
                    kind: vkind,
                    row_span: range.end_row.saturating_sub(range.start_row),
                    col_span: range.end.0.saturating_sub(range.start.0),
                    op: VisualRepeatOp::ReplaceChar(ch),
                });
            }
            return Ok(());
        }

        let (row, char_col) = cursor_row_char_col(editor);
        let orig_cursor = editor.cursor();
        let buf = editor.active_buffer();
        let lg = LineGraphemes::for_line(buf, row);
        if lg.is_empty() {
            return Ok(());
        }
        let g = lg.char_col_to_grapheme(char_col);
        if g + count > lg.len() {
            return Ok(());
        }
        let rope = buf.rope();
        let line_start_byte = rope.line_to_byte(row);
        let line_start_char = rope.line_to_char(row);
        let (sb, _) = lg.grapheme_byte_range(g);
        let (_, eb) = lg.grapheme_byte_range(g + count - 1);

        let replacement = if ch == '\n' {
            "\n".to_owned()
        } else {
            let mut s = String::with_capacity(ch.len_utf8() * count);
            for _ in 0..count {
                s.push(ch);
            }
            s
        };
        let new_cursor = if ch == '\n' {
            CharIdx(line_start_char + lg.grapheme_char_start(g) + 1)
        } else {
            CharIdx(line_start_char + lg.grapheme_char_start(g) + (count - 1))
        };
        let cs = ChangeSet::single(
            Edit::new(
                ByteIdx(line_start_byte + sb),
                ByteIdx(line_start_byte + eb),
                replacement,
            ),
            rope,
        )?;
        let tx = Transaction::new(
            cs,
            Some(orig_cursor),
            Some(new_cursor),
            None,
            TxOrigin::User,
        );
        editor.commit_active(tx)?;
        clamp_cursor_to_normal_grapheme(editor);
        if !self.replaying_dot {
            self.last_change = Some(RepeatableEdit::ReplaceChar { ch, count });
        }
        Ok(())
    }

    fn replace_linear_range(
        &self,
        editor: &mut EditorState,
        range: ResolvedRange,
        ch: char,
    ) -> Result<(), ModalError> {
        let orig_cursor = editor.cursor();
        let buf = editor.active_buffer();
        let rope = buf.rope();
        let s = range.start.0.min(rope.len_chars());
        let e = range.end.0.min(rope.len_chars());
        if s >= e {
            return Ok(());
        }
        let mut edits = Vec::new();
        for row in range.start_row..=range.end_row {
            let lg = LineGraphemes::for_line(buf, row);
            if lg.is_empty() {
                continue;
            }
            let line_start_char = rope.line_to_char(row);
            let line_start_byte = rope.line_to_byte(row);
            for g in 0..lg.len() {
                let gs_char = line_start_char + lg.grapheme_char_start(g);
                let ge_char = line_start_char + lg.grapheme_char_end(g);
                if ge_char > s && gs_char < e {
                    let (bs, be) = lg.grapheme_byte_range(g);
                    edits.push(Edit::new(
                        ByteIdx(line_start_byte + bs),
                        ByteIdx(line_start_byte + be),
                        ch.to_string(),
                    ));
                }
            }
        }
        if edits.is_empty() {
            return Ok(());
        }
        let cs = ChangeSet::from_edits(edits, rope)?;
        let tx = Transaction::new(
            cs,
            Some(orig_cursor),
            Some(CharIdx(s)),
            None,
            TxOrigin::User,
        );
        editor.commit_active(tx)?;
        clamp_cursor_to_normal_grapheme(editor);
        Ok(())
    }

    fn replace_block(
        &mut self,
        editor: &mut EditorState,
        geom: &BlockGeometry,
        ch: char,
        tabstop: u8,
    ) -> Result<(), ModalError> {
        let orig_cursor = editor.cursor();
        let buf = editor.active_buffer();
        let rope = buf.rope();
        let rep_w = char_display_width(ch).max(1);
        let mut edits = Vec::new();
        for row in geom.min_row..=geom.max_row {
            let lg = LineGraphemes::for_line(buf, row);
            if lg.is_empty() {
                continue;
            }
            let line_start_byte = rope.line_to_byte(row);
            let mut sb: Option<usize> = None;
            let mut eb: usize = 0;
            let mut span_dstart: usize = 0;
            let mut span_dend: usize = 0;
            for g in 0..lg.len() {
                let (dstart, dend) = lg.grapheme_display_bounds(g, tabstop);
                if dend > dstart && dstart <= geom.max_dcol && dend > geom.min_dcol {
                    let (bs, be) = lg.grapheme_byte_range(g);
                    if sb.is_none() {
                        sb = Some(bs);
                        span_dstart = dstart;
                    }
                    eb = be;
                    span_dend = dend;
                }
            }
            if let Some(start_b) = sb {
                let span_w = span_dend.saturating_sub(span_dstart);
                let copies = span_w / rep_w;
                let rem = span_w % rep_w;
                let mut rep_str = String::with_capacity(copies * ch.len_utf8() + rem);
                for _ in 0..copies {
                    rep_str.push(ch);
                }
                for _ in 0..rem {
                    rep_str.push(' ');
                }
                edits.push(Edit::new(
                    ByteIdx(line_start_byte + start_b),
                    ByteIdx(line_start_byte + eb),
                    rep_str,
                ));
            }
        }
        if edits.is_empty() {
            return Ok(());
        }
        let cs = ChangeSet::from_edits(edits, rope)?;
        let tx = Transaction::new(
            cs,
            Some(orig_cursor),
            Some(orig_cursor),
            None,
            TxOrigin::User,
        );
        editor.commit_active(tx)?;
        let lg = LineGraphemes::for_line(editor.active_buffer(), geom.min_row);
        let g = lg.display_col_to_grapheme(geom.min_dcol, tabstop);
        let c = lg.grapheme_to_char_col(g, false);
        set_cursor_row_char_col(editor, geom.min_row, c);
        self.motion_state.curswant = Some(current_display_col(editor));
        Ok(())
    }

    fn delete_block(
        &mut self,
        editor: &mut EditorState,
        geom: &BlockGeometry,
        tabstop: u8,
        undo_group: Option<UndoGroupId>,
    ) -> Result<(), ModalError> {
        let orig_cursor = editor.cursor();
        let buf = editor.active_buffer();
        let rope = buf.rope();
        let mut edits = Vec::new();
        for row in geom.min_row..=geom.max_row {
            let lg = LineGraphemes::for_line(buf, row);
            if let Some((sb, eb)) = block_row_byte_span(&lg, geom.min_dcol, geom.max_dcol, tabstop)
            {
                let line_start_byte = rope.line_to_byte(row);
                edits.push(Edit::new(
                    ByteIdx(line_start_byte + sb),
                    ByteIdx(line_start_byte + eb),
                    "",
                ));
            }
        }
        let origin = if undo_group.is_some() {
            TxOrigin::InsertGroup
        } else {
            TxOrigin::User
        };
        if !edits.is_empty() {
            let cs = ChangeSet::from_edits(edits, rope)?;
            let tx = Transaction::new(cs, Some(orig_cursor), Some(orig_cursor), undo_group, origin);
            editor.commit_active(tx)?;
        }
        let lg = LineGraphemes::for_line(editor.active_buffer(), geom.min_row);
        if undo_group.is_some() {
            let col = display_col_to_insert_char_col(&lg, geom.min_dcol, tabstop);
            let target = CharIdx(editor.active_buffer().rope().line_to_char(geom.min_row) + col);
            editor.set_cursor(target);
        } else {
            let g = lg.display_col_to_grapheme(geom.min_dcol, tabstop);
            let col = lg.grapheme_to_char_col(g, false);
            set_cursor_row_char_col(editor, geom.min_row, col);
        }
        self.motion_state.curswant = Some(current_display_col(editor));
        Ok(())
    }

    fn execute_paste(
        &mut self,
        editor: &mut EditorState,
        register: Option<RegisterName>,
        after: bool,
        count: usize,
    ) -> Result<(), ModalError> {
        let reg_name = register.unwrap_or(RegisterName::Unnamed);
        let entry = editor.read_register_with(
            reg_name,
            self.last_search.as_deref(),
            self.last_ex.as_deref(),
            self.last_inserted.as_deref(),
        );
        let Some(entry) = entry else {
            if self.mode.is_visual() {
                self.finish_visual_to_normal(editor);
            }
            return Ok(());
        };

        // Visual-mode paste replaces selection with register contents (saving replaced text to "")
        if let Mode::Visual(vkind) = self.mode {
            let Some(vis) = self.visual.take() else {
                return Ok(());
            };
            let cur = editor.cursor();
            self.last_visual = Some(LastVisualState {
                kind: vis.kind,
                anchor: vis.anchor,
                cursor: cur,
                block_want_eol: vis.block_want_eol,
            });
            record_visual_marks(editor, vis.anchor, cur);
            self.mode = Mode::Normal;
            if vkind == VisualKind::Block {
                let tabstop = editor.active_window().options.tabstop;
                let geom = compute_block_geometry(
                    editor.active_buffer(),
                    vis.anchor,
                    cur,
                    vis.block_want_eol,
                    tabstop,
                );
                let deleted = extract_block_entry(editor.active_buffer(), &geom, tabstop);
                self.delete_block(editor, &geom, tabstop, None)?;
                editor.delete_to_register(None, deleted, geom.min_row < geom.max_row);
                self.paste_entry(editor, &entry, false, count)?;
            } else {
                let old_total_lines = editor.active_buffer().len_lines().max(1);
                let range = visual_linear_range(editor.active_buffer(), vkind, vis.anchor, cur);
                self.delete_resolved_range(editor, None, range)?;
                if vkind == VisualKind::Line && entry.kind == RegisterKind::Linewise {
                    let deleted_all = range.start_row == 0 && range.end_row + 1 >= old_total_lines;
                    let deleted_at_eof =
                        range.end_row + 1 >= old_total_lines && range.start_row > 0;
                    if deleted_all {
                        let single_line = entry.text.strip_suffix('\n').unwrap_or(&entry.text);
                        let mut repeated = String::new();
                        for i in 0..count {
                            if i > 0 {
                                repeated.push('\n');
                            }
                            repeated.push_str(single_line);
                        }
                        let orig_cur = editor.cursor();
                        let len_bytes = editor.active_buffer().len_bytes();
                        let cs = ChangeSet::single(
                            Edit::new(ByteIdx(0), ByteIdx(len_bytes), repeated),
                            editor.active_buffer().rope(),
                        )?;
                        let tx = Transaction::new(
                            cs,
                            Some(orig_cur),
                            Some(CharIdx(0)),
                            None,
                            TxOrigin::User,
                        );
                        editor.commit_active(tx)?;
                        let lg = LineGraphemes::for_line(editor.active_buffer(), 0);
                        let g = lg.first_non_blank_normal_grapheme();
                        let c = lg.grapheme_to_char_col(g, false);
                        set_cursor_row_char_col(editor, 0, c);
                    } else {
                        self.paste_entry(editor, &entry, deleted_at_eof, count)?;
                    }
                } else {
                    self.paste_entry(editor, &entry, false, count)?;
                }
            }
            return Ok(());
        }

        self.paste_entry(editor, &entry, after, count)?;
        if !self.replaying_dot {
            self.last_change = Some(RepeatableEdit::Paste {
                register,
                after,
                count,
            });
        }
        Ok(())
    }

    fn paste_entry(
        &self,
        editor: &mut EditorState,
        entry: &RegisterEntry,
        after: bool,
        count: usize,
    ) -> Result<(), ModalError> {
        if entry.text.is_empty() && entry.kind != RegisterKind::Blockwise {
            return Ok(());
        }
        let orig_cursor = editor.cursor();
        let (row, char_col) = cursor_row_char_col(editor);

        match entry.kind {
            RegisterKind::Charwise => {
                let repeated = entry.text.repeat(count);
                let repeated_chars = repeated.chars().count();
                let buf = editor.active_buffer();
                let rope = buf.rope();
                let lg = LineGraphemes::for_line(buf, row);
                let ins_col = if lg.is_empty() {
                    0
                } else if after {
                    let g = lg
                        .char_col_to_grapheme(char_col)
                        .min(lg.max_normal_grapheme());
                    lg.grapheme_char_end(g)
                } else {
                    let g = lg
                        .char_col_to_grapheme(char_col)
                        .min(lg.max_normal_grapheme());
                    lg.grapheme_char_start(g)
                };
                let ins_char = rope.line_to_char(row) + ins_col;
                let ins_byte = rope.char_to_byte(ins_char);
                let new_cursor = CharIdx(ins_char + repeated_chars.saturating_sub(1));
                let cs = ChangeSet::single(
                    Edit::new(ByteIdx(ins_byte), ByteIdx(ins_byte), repeated),
                    rope,
                )?;
                let tx = Transaction::new(
                    cs,
                    Some(orig_cursor),
                    Some(new_cursor),
                    None,
                    TxOrigin::User,
                );
                editor.commit_active(tx)?;
                clamp_cursor_to_normal_grapheme(editor);
            }
            RegisterKind::Linewise => {
                let single_line = entry.text.strip_suffix('\n').unwrap_or(&entry.text);
                let mut repeated = String::new();
                for i in 0..count {
                    if i > 0 {
                        repeated.push('\n');
                    }
                    repeated.push_str(single_line);
                }
                let buf = editor.active_buffer();
                let rope = buf.rope();
                let (ins_byte, payload, target_row) = if after {
                    let line_end_char = rope.line_to_char(row) + line_content_char_len(buf, row);
                    let b = rope.char_to_byte(line_end_char);
                    (b, format!("\n{repeated}"), row + 1)
                } else {
                    let b = rope.line_to_byte(row);
                    (b, format!("{repeated}\n"), row)
                };
                let cs = ChangeSet::single(
                    Edit::new(ByteIdx(ins_byte), ByteIdx(ins_byte), payload),
                    rope,
                )?;
                let tx = Transaction::new(
                    cs,
                    Some(orig_cursor),
                    Some(CharIdx(0)),
                    None,
                    TxOrigin::User,
                );
                editor.commit_active(tx)?;
                let lg = LineGraphemes::for_line(editor.active_buffer(), target_row);
                let g = lg.first_non_blank_normal_grapheme();
                let c = lg.grapheme_to_char_col(g, false);
                set_cursor_row_char_col(editor, target_row, c);
            }
            RegisterKind::Blockwise => {
                let tabstop = editor.active_window().options.tabstop;
                let lines: Vec<&str> = entry.text.split('\n').collect();
                let buf = editor.active_buffer();
                let rope = buf.rope();
                let lg0 = LineGraphemes::for_line(buf, row);
                let target_dcol = if lg0.is_empty() {
                    0
                } else {
                    let g = lg0
                        .char_col_to_grapheme(char_col)
                        .min(lg0.max_normal_grapheme());
                    let (ds, de) = lg0.grapheme_display_bounds(g, tabstop);
                    if after { de } else { ds }
                };

                let total_lines = buf.len_lines().max(1);
                let mut edits = Vec::new();
                let mut eof_append = String::new();

                for (i, piece) in lines.iter().enumerate() {
                    let seg = piece.repeat(count);
                    let r = row + i;
                    if r < total_lines {
                        let r_lg = LineGraphemes::for_line(buf, r);
                        let line_w = r_lg.total_display_width(tabstop);
                        if line_w < target_dcol {
                            let content_end_byte = rope
                                .char_to_byte(rope.line_to_char(r) + line_content_char_len(buf, r));
                            let pad = " ".repeat(target_dcol - line_w);
                            edits.push(Edit::new(
                                ByteIdx(content_end_byte),
                                ByteIdx(content_end_byte),
                                format!("{pad}{seg}"),
                            ));
                        } else {
                            let ins_col =
                                display_col_to_insert_char_col(&r_lg, target_dcol, tabstop);
                            let ins_byte = rope.char_to_byte(rope.line_to_char(r) + ins_col);
                            edits.push(Edit::new(ByteIdx(ins_byte), ByteIdx(ins_byte), seg));
                        }
                    } else {
                        eof_append.push('\n');
                        for _ in 0..target_dcol {
                            eof_append.push(' ');
                        }
                        eof_append.push_str(&seg);
                    }
                }
                if !eof_append.is_empty() {
                    let eof_b = rope.len_bytes();
                    edits.push(Edit::new(ByteIdx(eof_b), ByteIdx(eof_b), eof_append));
                }
                if !edits.is_empty() {
                    let cs = ChangeSet::from_edits(edits, rope)?;
                    let tx = Transaction::new(
                        cs,
                        Some(orig_cursor),
                        Some(orig_cursor),
                        None,
                        TxOrigin::User,
                    );
                    editor.commit_active(tx)?;
                }
                let final_lg = LineGraphemes::for_line(editor.active_buffer(), row);
                let g = final_lg.display_col_to_grapheme(target_dcol, tabstop);
                let col = final_lg.grapheme_to_char_col(g, false);
                set_cursor_row_char_col(editor, row, col);
            }
        }
        Ok(())
    }

    fn shift_lines(
        &self,
        editor: &mut EditorState,
        start_row: usize,
        end_row: usize,
        indent: bool,
        count: usize,
    ) -> Result<(), ModalError> {
        let orig_cursor = editor.cursor();
        let buf = editor.active_buffer();
        let rope = buf.rope();
        let tabstop = usize::from(editor.active_window().options.tabstop.max(1));
        let shift_width = tabstop * count.max(1);
        let mut edits = Vec::new();
        for r in start_row..=end_row.min(buf.len_lines().saturating_sub(1)) {
            let line_start_byte = rope.line_to_byte(r);
            let content_len = line_content_char_len(buf, r);
            if content_len == 0 {
                continue;
            }
            if indent {
                let pad = "\t".repeat(count.max(1));
                edits.push(Edit::new(
                    ByteIdx(line_start_byte),
                    ByteIdx(line_start_byte),
                    pad,
                ));
            } else {
                let line_str: String = rope.line(r).chars().take(content_len).collect();
                let mut remove_bytes = 0usize;
                let mut removed_cols = 0usize;
                for ch in line_str.chars() {
                    if removed_cols >= shift_width {
                        break;
                    }
                    if ch == ' ' {
                        remove_bytes += 1;
                        removed_cols += 1;
                    } else if ch == '\t' {
                        remove_bytes += 1;
                        removed_cols += tabstop - (removed_cols % tabstop);
                    } else {
                        break;
                    }
                }
                if remove_bytes > 0 {
                    edits.push(Edit::new(
                        ByteIdx(line_start_byte),
                        ByteIdx(line_start_byte + remove_bytes),
                        "",
                    ));
                }
            }
        }
        if edits.is_empty() {
            return Ok(());
        }
        let cs = ChangeSet::from_edits(edits, rope)?;
        let tx = Transaction::new(
            cs,
            Some(orig_cursor),
            Some(orig_cursor),
            None,
            TxOrigin::User,
        );
        editor.commit_active(tx)?;
        let lg = LineGraphemes::for_line(editor.active_buffer(), start_row);
        let g = lg.first_non_blank_normal_grapheme();
        let c = lg.grapheme_to_char_col(g, false);
        set_cursor_row_char_col(editor, start_row, c);
        Ok(())
    }

    fn execute_join_lines(
        &mut self,
        editor: &mut EditorState,
        count: usize,
        preserve_spaces: bool,
    ) -> Result<(), ModalError> {
        let (start_row, end_row, is_visual) = if let Mode::Visual(vkind) = self.mode {
            let Some(vis) = self.visual.take() else {
                return Ok(());
            };
            let cur = editor.cursor();
            self.last_visual = Some(LastVisualState {
                kind: vis.kind,
                anchor: vis.anchor,
                cursor: cur,
                block_want_eol: vis.block_want_eol,
            });
            record_visual_marks(editor, vis.anchor, cur);
            self.mode = Mode::Normal;
            let range = visual_linear_range(editor.active_buffer(), vkind, vis.anchor, cur);
            let end_r = if range.start_row == range.end_row {
                (range.start_row + 1).min(editor.active_buffer().len_lines().saturating_sub(1))
            } else {
                range.end_row
            };
            (range.start_row, end_r, true)
        } else {
            let (r, _) = cursor_row_char_col(editor);
            let total = editor.active_buffer().len_lines().max(1);
            let lines_to_join = count.max(2);
            let end_r = (r + lines_to_join - 1).min(total - 1);
            (r, end_r, false)
        };

        if end_row <= start_row {
            return Ok(());
        }

        let orig_cursor = editor.cursor();
        let buf = editor.active_buffer();
        let rope = buf.rope();
        let mut edits = Vec::new();
        let start_content_len = line_content_char_len(buf, start_row);
        let mut joined_len = start_content_len;
        let mut accumulated_last_char = if start_content_len > 0 {
            Some(rope.char(rope.line_to_char(start_row) + start_content_len - 1))
        } else {
            None
        };
        let mut final_join_col_chars = start_content_len;

        for r in start_row..end_row {
            let line_start_char = rope.line_to_char(r);
            let content_len = line_content_char_len(buf, r);
            let eol_char = line_start_char + content_len;
            let eol_byte = rope.char_to_byte(eol_char);

            let next_start_char = rope.line_to_char(r + 1);
            let next_content_len = line_content_char_len(buf, r + 1);
            let leading_ws_chars = if preserve_spaces {
                0
            } else {
                rope.line(r + 1)
                    .chars()
                    .take(next_content_len)
                    .take_while(|&c| c == ' ' || c == '\t')
                    .count()
            };
            let next_nonblank_byte = rope.char_to_byte(next_start_char + leading_ws_chars);
            let trimmed_next_len = next_content_len.saturating_sub(leading_ws_chars);

            let sep = if preserve_spaces
                || trimmed_next_len == 0
                || matches!(accumulated_last_char, None | Some(' ' | '\t'))
            {
                ""
            } else {
                " "
            };

            if r + 1 == end_row {
                final_join_col_chars = joined_len;
            }
            joined_len += sep.chars().count() + trimmed_next_len;
            if trimmed_next_len > 0 {
                accumulated_last_char = Some(rope.char(next_start_char + next_content_len - 1));
            }
            edits.push(Edit::new(
                ByteIdx(eol_byte),
                ByteIdx(next_nonblank_byte),
                sep,
            ));
        }

        let new_cursor = CharIdx(rope.line_to_char(start_row) + final_join_col_chars);
        let cs = ChangeSet::from_edits(edits, rope)?;
        let tx = Transaction::new(
            cs,
            Some(orig_cursor),
            Some(new_cursor),
            None,
            TxOrigin::User,
        );
        editor.commit_active(tx)?;
        clamp_cursor_to_normal_grapheme(editor);
        if !self.replaying_dot {
            if is_visual {
                self.last_change = Some(RepeatableEdit::VisualEdit {
                    kind: VisualKind::Line,
                    row_span: end_row.saturating_sub(start_row),
                    col_span: 0,
                    op: VisualRepeatOp::Join { preserve_spaces },
                });
            } else {
                self.last_change = Some(RepeatableEdit::JoinLines {
                    count,
                    preserve_spaces,
                });
            }
        }
        Ok(())
    }

    fn execute_toggle_case(
        &mut self,
        editor: &mut EditorState,
        count: usize,
    ) -> Result<(), ModalError> {
        if let Mode::Visual(vkind) = self.mode {
            let Some(vis) = self.visual.take() else {
                return Ok(());
            };
            let cur = editor.cursor();
            self.last_visual = Some(LastVisualState {
                kind: vis.kind,
                anchor: vis.anchor,
                cursor: cur,
                block_want_eol: vis.block_want_eol,
            });
            record_visual_marks(editor, vis.anchor, cur);
            self.mode = Mode::Normal;
            if vkind == VisualKind::Block {
                let tabstop = editor.active_window().options.tabstop;
                let geom = compute_block_geometry(
                    editor.active_buffer(),
                    vis.anchor,
                    cur,
                    vis.block_want_eol,
                    tabstop,
                );
                let buf = editor.active_buffer();
                let rope = buf.rope();
                let mut edits = Vec::new();
                for row in geom.min_row..=geom.max_row {
                    let lg = LineGraphemes::for_line(buf, row);
                    if let Some((sb, eb)) =
                        block_row_byte_span(&lg, geom.min_dcol, geom.max_dcol, tabstop)
                    {
                        let line_b = rope.line_to_byte(row);
                        let orig_str = &lg.line_text[sb..eb];
                        let toggled = toggle_case_str(orig_str);
                        edits.push(Edit::new(
                            ByteIdx(line_b + sb),
                            ByteIdx(line_b + eb),
                            toggled,
                        ));
                    }
                }
                if !edits.is_empty() {
                    let cs = ChangeSet::from_edits(edits, rope)?;
                    let tx = Transaction::new(cs, Some(cur), Some(cur), None, TxOrigin::User);
                    editor.commit_active(tx)?;
                }
                let lg = LineGraphemes::for_line(editor.active_buffer(), geom.min_row);
                let g = lg.display_col_to_grapheme(geom.min_dcol, tabstop);
                set_cursor_row_char_col(editor, geom.min_row, lg.grapheme_to_char_col(g, false));
                return Ok(());
            }
            let range = visual_linear_range(editor.active_buffer(), vkind, vis.anchor, cur);
            let buf = editor.active_buffer();
            let rope = buf.rope();
            let s_char = range.start.0.min(rope.len_chars());
            let e_char = range.end.0.min(rope.len_chars());
            if s_char < e_char {
                let sb = rope.char_to_byte(s_char);
                let eb = rope.char_to_byte(e_char);
                let orig = rope.slice(s_char..e_char).to_string();
                let toggled = toggle_case_str(&orig);
                let cs = ChangeSet::single(Edit::new(ByteIdx(sb), ByteIdx(eb), toggled), rope)?;
                let tx =
                    Transaction::new(cs, Some(cur), Some(CharIdx(s_char)), None, TxOrigin::User);
                editor.commit_active(tx)?;
                clamp_cursor_to_normal_grapheme(editor);
            }
            if !self.replaying_dot {
                self.last_change = Some(RepeatableEdit::VisualEdit {
                    kind: vkind,
                    row_span: range.end_row.saturating_sub(range.start_row),
                    col_span: range.end.0.saturating_sub(range.start.0),
                    op: VisualRepeatOp::ToggleCase,
                });
            }
            return Ok(());
        }

        let (row, char_col) = cursor_row_char_col(editor);
        let orig_cursor = editor.cursor();
        let buf = editor.active_buffer();
        let lg = LineGraphemes::for_line(buf, row);
        if lg.is_empty() {
            return Ok(());
        }
        let g = lg.char_col_to_grapheme(char_col);
        if g >= lg.len() {
            return Ok(());
        }
        let n = count.min(lg.len() - g);
        let rope = buf.rope();
        let line_start_byte = rope.line_to_byte(row);
        let line_start_char = rope.line_to_char(row);
        let (sb, _) = lg.grapheme_byte_range(g);
        let (_, eb) = lg.grapheme_byte_range(g + n - 1);
        let toggled = toggle_case_str(&lg.line_text[sb..eb]);
        let end_g = (g + n).min(lg.max_normal_grapheme());
        let new_cursor = CharIdx(line_start_char + lg.grapheme_to_char_col(end_g, false));
        let cs = ChangeSet::single(
            Edit::new(
                ByteIdx(line_start_byte + sb),
                ByteIdx(line_start_byte + eb),
                toggled,
            ),
            rope,
        )?;
        let tx = Transaction::new(
            cs,
            Some(orig_cursor),
            Some(new_cursor),
            None,
            TxOrigin::User,
        );
        editor.commit_active(tx)?;
        if !self.replaying_dot {
            self.last_change = Some(RepeatableEdit::ToggleCaseChar(count));
        }
        Ok(())
    }

    fn execute_repeat_last_change(
        &mut self,
        editor: &mut EditorState,
        override_count: Option<usize>,
    ) -> Result<(), ModalError> {
        let Some(last) = self.last_change.clone() else {
            return Ok(());
        };
        let prev_replaying = self.replaying_dot;
        self.replaying_dot = true;
        let res = self.run_repeatable_edit(last, editor, override_count);
        self.replaying_dot = prev_replaying;
        res
    }

    fn run_repeatable_edit(
        &mut self,
        edit: RepeatableEdit,
        editor: &mut EditorState,
        override_count: Option<usize>,
    ) -> Result<(), ModalError> {
        match edit {
            RepeatableEdit::NormalOperator {
                op,
                register,
                count,
                target,
            } => {
                let effective_c = override_count.unwrap_or(count).max(1);
                let final_target = match target {
                    OperatorTarget::Motion { motion, count: mc } => OperatorTarget::Motion {
                        motion,
                        count: override_count.unwrap_or(mc).max(1),
                    },
                    OperatorTarget::TextObject { spec, count: tc } => OperatorTarget::TextObject {
                        spec,
                        count: override_count.unwrap_or(tc).max(1),
                    },
                    other => other,
                };
                self.execute_apply_operator(editor, op, register, effective_c, final_target)?;
            }
            RepeatableEdit::InsertSession { pos, count, keys } => {
                let n = override_count.unwrap_or(count).max(1);
                self.enter_insert(pos, editor)?;
                self.active_insert_kind = Some(ActiveInsertKind::Normal { pos, count: n });
                self.active_insert_keys = keys.clone();
                self.active_insert_text.clear();
                self.replay_insert_keys(&keys, editor)?;
            }
            RepeatableEdit::ChangeTarget {
                register,
                count,
                target,
                keys,
            } => {
                let effective_c = override_count.unwrap_or(count).max(1);
                let final_target = match target {
                    OperatorTarget::Motion { motion, count: mc } => OperatorTarget::Motion {
                        motion,
                        count: override_count.unwrap_or(mc).max(1),
                    },
                    OperatorTarget::TextObject { spec, count: tc } => OperatorTarget::TextObject {
                        spec,
                        count: override_count.unwrap_or(tc).max(1),
                    },
                    other => other,
                };
                self.execute_apply_operator(
                    editor,
                    OperatorKind::Change,
                    register,
                    effective_c,
                    final_target,
                )?;
                self.replay_insert_keys(&keys, editor)?;
            }
            RepeatableEdit::SubstituteChars {
                register,
                count,
                keys,
            } => {
                let c = override_count.unwrap_or(count).max(1);
                self.execute_substitute_chars(editor, register, c)?;
                self.replay_insert_keys(&keys, editor)?;
            }
            RepeatableEdit::SubstituteLines {
                register,
                count,
                keys,
            } => {
                let c = override_count.unwrap_or(count).max(1);
                self.execute_substitute_lines(editor, register, c)?;
                self.replay_insert_keys(&keys, editor)?;
            }
            RepeatableEdit::ReplaceChar { ch, count } => {
                let c = override_count.unwrap_or(count).max(1);
                self.execute_replace_char(editor, ch, c)?;
            }
            RepeatableEdit::Surround(action) => {
                self.execute_surround(*action, editor)?;
            }
            RepeatableEdit::DeleteCharUnderCursor(count) => {
                let c = override_count.unwrap_or(count).max(1);
                self.delete_chars_under_cursor(editor, c)?;
            }
            RepeatableEdit::DeleteCharBeforeCursor(count) => {
                let c = override_count.unwrap_or(count).max(1);
                self.delete_chars_before_cursor(editor, c)?;
            }
            RepeatableEdit::Paste {
                register,
                after,
                count,
            } => {
                let c = override_count.unwrap_or(count).max(1);
                self.execute_paste(editor, register, after, c)?;
            }
            RepeatableEdit::JoinLines {
                count,
                preserve_spaces,
            } => {
                let c = override_count.unwrap_or(count).max(1);
                self.execute_join_lines(editor, c, preserve_spaces)?;
            }
            RepeatableEdit::ToggleCaseChar(count) => {
                let c = override_count.unwrap_or(count).max(1);
                self.execute_toggle_case(editor, c)?;
            }
            RepeatableEdit::VisualEdit {
                kind,
                row_span,
                col_span,
                op,
            } => {
                let (cur_row, cur_col) = cursor_row_char_col(editor);
                let total_lines = editor.active_buffer().len_lines().max(1);
                let end_row = (cur_row + row_span).min(total_lines - 1);
                let anchor = editor.cursor();
                if kind == VisualKind::Block {
                    let tabstop = editor.active_window().options.tabstop;
                    let lg0 = LineGraphemes::for_line(editor.active_buffer(), cur_row);
                    let g0 = lg0
                        .char_col_to_grapheme(cur_col)
                        .min(lg0.max_normal_grapheme());
                    let (min_dcol, _) = lg0.grapheme_display_bounds(g0, tabstop);
                    let max_dcol = min_dcol + col_span.saturating_sub(1);
                    let geom = BlockGeometry {
                        min_row: cur_row,
                        max_row: end_row,
                        min_dcol,
                        max_dcol,
                        want_eol: false,
                    };
                    match op {
                        VisualRepeatOp::Delete => {
                            let entry = extract_block_entry(editor.active_buffer(), &geom, tabstop);
                            self.delete_block(editor, &geom, tabstop, None)?;
                            editor.delete_to_register(None, entry, geom.min_row < geom.max_row);
                        }
                        VisualRepeatOp::ReplaceChar(ch) => {
                            self.replace_block(editor, &geom, ch, tabstop)?;
                        }
                        VisualRepeatOp::BlockInsert {
                            after,
                            want_eol,
                            keys,
                        } => {
                            let end_lg = LineGraphemes::for_line(editor.active_buffer(), end_row);
                            let end_g = end_lg.display_col_to_grapheme(max_dcol, tabstop);
                            let end_c = end_lg.grapheme_to_char_col(end_g, false);
                            let end_cursor = CharIdx(
                                editor.active_buffer().rope().line_to_char(end_row) + end_c,
                            );
                            self.mode = Mode::Visual(VisualKind::Block);
                            self.visual = Some(VisualState {
                                kind: VisualKind::Block,
                                anchor,
                                block_want_eol: want_eol,
                            });
                            editor.set_cursor(end_cursor);
                            self.enter_visual_block_insert(editor, after)?;
                            self.replay_insert_keys(&keys, editor)?;
                        }
                        VisualRepeatOp::BlockChange { keys } => {
                            let end_lg = LineGraphemes::for_line(editor.active_buffer(), end_row);
                            let end_g = end_lg.display_col_to_grapheme(max_dcol, tabstop);
                            let end_c = end_lg.grapheme_to_char_col(end_g, false);
                            let end_cursor = CharIdx(
                                editor.active_buffer().rope().line_to_char(end_row) + end_c,
                            );
                            self.execute_block_visual_operator(
                                editor,
                                OperatorKind::Change,
                                None,
                                1,
                                anchor,
                                end_cursor,
                                false,
                            )?;
                            self.replay_insert_keys(&keys, editor)?;
                        }
                        _ => {}
                    }
                } else {
                    let end_cursor = if kind == VisualKind::Line {
                        CharIdx(editor.active_buffer().rope().line_to_char(end_row))
                    } else {
                        CharIdx(
                            (anchor.0 + col_span.saturating_sub(1))
                                .min(editor.active_buffer().len_chars()),
                        )
                    };
                    self.mode = Mode::Visual(kind);
                    self.visual = Some(VisualState {
                        kind,
                        anchor,
                        block_want_eol: false,
                    });
                    editor.set_cursor(end_cursor);
                    match op {
                        VisualRepeatOp::Delete => {
                            self.execute_visual_operator(editor, OperatorKind::Delete, None, 1)?;
                        }
                        VisualRepeatOp::Indent => {
                            self.execute_visual_operator(editor, OperatorKind::Indent, None, 1)?;
                        }
                        VisualRepeatOp::Dedent => {
                            self.execute_visual_operator(editor, OperatorKind::Dedent, None, 1)?;
                        }
                        VisualRepeatOp::ToggleCase => {
                            self.execute_toggle_case(editor, 1)?;
                        }
                        VisualRepeatOp::Join { preserve_spaces } => {
                            self.execute_join_lines(editor, 1, preserve_spaces)?;
                        }
                        VisualRepeatOp::ReplaceChar(ch) => {
                            self.execute_replace_char(editor, ch, 1)?;
                        }
                        VisualRepeatOp::Change { keys } => {
                            self.execute_visual_operator(editor, OperatorKind::Change, None, 1)?;
                            self.replay_insert_keys(&keys, editor)?;
                        }
                        VisualRepeatOp::BlockInsert { .. } | VisualRepeatOp::BlockChange { .. } => {
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn replay_insert_keys(
        &mut self,
        keys: &[KeyPress],
        editor: &mut EditorState,
    ) -> Result<(), ModalError> {
        let mut exited = false;
        for &kp in keys {
            let ctx = build_scope_ctx(editor);
            let actions = self.handle_key(kp, &ctx);
            for a in actions {
                if a == Action::ExitInsert {
                    exited = true;
                }
                self.dispatch_action(a, editor)?;
            }
        }
        if !exited && self.mode == Mode::Insert {
            self.exit_insert(editor)?;
        }
        Ok(())
    }

    fn execute_play_macro(
        &mut self,
        reg: Option<char>,
        count: usize,
        editor: &mut EditorState,
    ) -> Result<DispatchOutcome, ModalError> {
        let Some((_played_reg, keys)) = self.macro_recorder.prepare_replay(reg, editor)? else {
            return Ok(DispatchOutcome::Continue);
        };
        if keys.is_empty() {
            return Ok(DispatchOutcome::Continue);
        }

        self.macro_recorder.enter_replay()?;
        let mut final_outcome = DispatchOutcome::Continue;

        let res: Result<DispatchOutcome, ModalError> = (|| {
            for _ in 0..count {
                for &kp in &keys {
                    self.macro_recorder.tick_step()?;
                    // Rebuild fresh ScopeContext from editor before EVERY replayed key (SPEC §3.2)
                    let ctx = build_scope_ctx(editor);
                    let actions = self.handle_key(kp, &ctx);
                    for action in actions {
                        let outcome = self.execute_action(action, editor)?;
                        if matches!(
                            outcome,
                            DispatchOutcome::Quit
                                | DispatchOutcome::CQuit
                                | DispatchOutcome::Suspend
                        ) {
                            return Ok(outcome);
                        }
                        final_outcome = outcome;
                    }
                }
            }
            Ok(final_outcome)
        })();

        self.macro_recorder.exit_replay();
        res
    }

    fn execute_quickfix_select_current(
        &mut self,
        editor: &mut EditorState,
    ) -> Result<DispatchOutcome, ModalError> {
        let qf_win = editor.active_window();
        let qf_win_id = qf_win.id;
        let Some(qf_kind) = qf_win.qf_kind else {
            return Ok(DispatchOutcome::Continue);
        };
        let row = editor.cursor_row_byte_col().0.0;
        let origin_opt = qf_win.qf_origin_window;

        let entry = match qf_kind {
            QfWindowKind::Quickfix => editor.quickfix_mut().select(row).cloned(),
            QfWindowKind::Location(loc_win_id) => editor
                .window(loc_win_id)
                .and_then(|w| w.loclist.entries().get(row).cloned()),
        };

        let Some(entry) = entry else {
            return Err(ModalError::NoQuickfixEntry);
        };

        self.exit_visual_on_focus_change();
        let active_tab_wids = editor
            .tabs()
            .get(&editor.active_tab_id())
            .cloned()
            .unwrap_or_default();

        let valid_target = |id: WindowId| -> bool {
            id != qf_win_id
                && active_tab_wids.contains(&id)
                && editor.window(id).is_some_and(|w| w.qf_kind.is_none())
        };

        let target_win = origin_opt
            .filter(|&id| valid_target(id))
            .or_else(|| active_tab_wids.iter().copied().find(|&id| valid_target(id)))
            .unwrap_or_else(|| editor.split_active(SplitAxis::Horizontal, false));

        editor.focus_window(target_win);
        if let QfWindowKind::Location(loc_win_id) = qf_kind
            && target_win == loc_win_id
        {
            editor.active_loclist_mut().select(row);
        }
        editor.jump_to_quickfix_entry(&entry)?;
        Ok(DispatchOutcome::Continue)
    }

    fn execute_ex_command(
        &mut self,
        cmd: ExCommand,
        editor: &mut EditorState,
    ) -> Result<DispatchOutcome, ModalError> {
        match cmd {
            ExCommand::NoOp => Ok(DispatchOutcome::Continue),
            ExCommand::Quit => {
                if editor.active_tab_window_count() > 1 || editor.tab_count() > 1 {
                    self.exit_visual_on_focus_change();
                    editor.close_active_window().map_err(map_layout_error)?;
                    Ok(DispatchOutcome::Continue)
                } else if editor.any_dirty() {
                    if self.confirm_on_ex {
                        self.start_confirm_prompt(ExCommand::Quit, editor);
                        Ok(DispatchOutcome::Continue)
                    } else {
                        Err(ModalError::DirtyBuffer)
                    }
                } else {
                    Ok(DispatchOutcome::Quit)
                }
            }
            ExCommand::ForceQuit => {
                if editor.active_tab_window_count() > 1 || editor.tab_count() > 1 {
                    self.exit_visual_on_focus_change();
                    editor.close_active_window().map_err(map_layout_error)?;
                    Ok(DispatchOutcome::Continue)
                } else {
                    Ok(DispatchOutcome::Quit)
                }
            }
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
                    Err(ModalError::DirtyBuffer)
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
                self.search_engine.clear_highlight();
                self.search_highlight_active = false;
                self.last_current_match = None;
                editor.clear_search_highlights();
                self.status_message = None;
                Ok(DispatchOutcome::Continue)
            }
            ExCommand::Edit(path) => {
                if self.confirm_on_ex && editor.active_buffer().is_dirty() {
                    self.start_confirm_prompt(ExCommand::Edit(path), editor);
                    return Ok(DispatchOutcome::Continue);
                }
                self.exit_visual_on_focus_change();
                if let Some(p) = path {
                    editor.open_file(Path::new(&p))?;
                }
                self.sync_search_highlights(editor, None);
                Ok(DispatchOutcome::Continue)
            }
            ExCommand::Split(path) => {
                self.exit_visual_on_focus_change();
                editor.split_active(SplitAxis::Horizontal, editor.splitbelow());
                if let Some(p) = path {
                    editor.open_file(Path::new(&p))?;
                }
                Ok(DispatchOutcome::Continue)
            }
            ExCommand::VSplit(path) => {
                self.exit_visual_on_focus_change();
                editor.split_active(SplitAxis::Vertical, editor.splitright());
                if let Some(p) = path {
                    editor.open_file(Path::new(&p))?;
                }
                Ok(DispatchOutcome::Continue)
            }
            ExCommand::Close => {
                self.exit_visual_on_focus_change();
                editor.close_active_window().map_err(map_layout_error)?;
                Ok(DispatchOutcome::Continue)
            }
            ExCommand::Only => {
                self.exit_visual_on_focus_change();
                editor.only_active_window();
                Ok(DispatchOutcome::Continue)
            }
            ExCommand::TabNew(path) => {
                self.exit_visual_on_focus_change();
                editor.new_tab();
                if let Some(p) = path {
                    editor.open_file(Path::new(&p))?;
                }
                Ok(DispatchOutcome::Continue)
            }
            ExCommand::TabClose => {
                self.exit_visual_on_focus_change();
                editor.close_tab().map_err(map_layout_error)?;
                Ok(DispatchOutcome::Continue)
            }
            ExCommand::TabNext => {
                self.exit_visual_on_focus_change();
                editor.next_tab();
                Ok(DispatchOutcome::Continue)
            }
            ExCommand::TabPrev => {
                self.exit_visual_on_focus_change();
                editor.prev_tab();
                Ok(DispatchOutcome::Continue)
            }
            ExCommand::CNext => {
                let entry = editor
                    .quickfix_mut()
                    .next()
                    .cloned()
                    .ok_or(ModalError::NoQuickfixEntry)?;
                self.jump_qf_from_ex(editor, QfWindowKind::Quickfix, &entry)?;
                Ok(DispatchOutcome::Continue)
            }
            ExCommand::CPrev => {
                let entry = editor
                    .quickfix_mut()
                    .prev()
                    .cloned()
                    .ok_or(ModalError::NoQuickfixEntry)?;
                self.jump_qf_from_ex(editor, QfWindowKind::Quickfix, &entry)?;
                Ok(DispatchOutcome::Continue)
            }
            ExCommand::CFirst => {
                let entry = editor
                    .quickfix_mut()
                    .first()
                    .cloned()
                    .ok_or(ModalError::NoQuickfixEntry)?;
                self.jump_qf_from_ex(editor, QfWindowKind::Quickfix, &entry)?;
                Ok(DispatchOutcome::Continue)
            }
            ExCommand::CLast => {
                let entry = editor
                    .quickfix_mut()
                    .last()
                    .cloned()
                    .ok_or(ModalError::NoQuickfixEntry)?;
                self.jump_qf_from_ex(editor, QfWindowKind::Quickfix, &entry)?;
                Ok(DispatchOutcome::Continue)
            }
            ExCommand::CC(idx) => {
                let entry = match idx {
                    Some(n) => editor.quickfix_mut().select(n.saturating_sub(1)).cloned(),
                    None => editor.quickfix().current().cloned(),
                }
                .ok_or(ModalError::NoQuickfixEntry)?;
                self.jump_qf_from_ex(editor, QfWindowKind::Quickfix, &entry)?;
                Ok(DispatchOutcome::Continue)
            }
            ExCommand::COpen => {
                self.exit_visual_on_focus_change();
                editor.open_quickfix_window(QfWindowKind::Quickfix);
                Ok(DispatchOutcome::Continue)
            }
            ExCommand::CClose => {
                self.exit_visual_on_focus_change();
                editor.close_quickfix_window(QfWindowKind::Quickfix);
                Ok(DispatchOutcome::Continue)
            }
            ExCommand::LNext => {
                let wid = self.loclist_owner_window(editor);
                let entry = {
                    if editor.active_window_id() != wid {
                        editor.focus_window(wid);
                    }
                    editor.active_loclist_mut().next().cloned()
                }
                .ok_or(ModalError::NoQuickfixEntry)?;
                editor.jump_to_quickfix_entry(&entry)?;
                Ok(DispatchOutcome::Continue)
            }
            ExCommand::LPrev => {
                let wid = self.loclist_owner_window(editor);
                let entry = {
                    if editor.active_window_id() != wid {
                        editor.focus_window(wid);
                    }
                    editor.active_loclist_mut().prev().cloned()
                }
                .ok_or(ModalError::NoQuickfixEntry)?;
                editor.jump_to_quickfix_entry(&entry)?;
                Ok(DispatchOutcome::Continue)
            }
            ExCommand::LFirst => {
                let wid = self.loclist_owner_window(editor);
                let entry = {
                    if editor.active_window_id() != wid {
                        editor.focus_window(wid);
                    }
                    editor.active_loclist_mut().first().cloned()
                }
                .ok_or(ModalError::NoQuickfixEntry)?;
                editor.jump_to_quickfix_entry(&entry)?;
                Ok(DispatchOutcome::Continue)
            }
            ExCommand::LLast => {
                let wid = self.loclist_owner_window(editor);
                let entry = {
                    if editor.active_window_id() != wid {
                        editor.focus_window(wid);
                    }
                    editor.active_loclist_mut().last().cloned()
                }
                .ok_or(ModalError::NoQuickfixEntry)?;
                editor.jump_to_quickfix_entry(&entry)?;
                Ok(DispatchOutcome::Continue)
            }
            ExCommand::LL(idx) => {
                let wid = self.loclist_owner_window(editor);
                let entry = {
                    if editor.active_window_id() != wid {
                        editor.focus_window(wid);
                    }
                    match idx {
                        Some(n) => editor
                            .active_loclist_mut()
                            .select(n.saturating_sub(1))
                            .cloned(),
                        None => editor.active_loclist().current().cloned(),
                    }
                }
                .ok_or(ModalError::NoQuickfixEntry)?;
                editor.jump_to_quickfix_entry(&entry)?;
                Ok(DispatchOutcome::Continue)
            }
            ExCommand::LOpen => {
                self.exit_visual_on_focus_change();
                let wid = self.loclist_owner_window(editor);
                editor.open_quickfix_window(QfWindowKind::Location(wid));
                Ok(DispatchOutcome::Continue)
            }
            ExCommand::LClose => {
                self.exit_visual_on_focus_change();
                let wid = self.loclist_owner_window(editor);
                editor.close_quickfix_window(QfWindowKind::Location(wid));
                Ok(DispatchOutcome::Continue)
            }
            ExCommand::DiffThis => {
                editor.set_active_diff(true);
                Ok(DispatchOutcome::Continue)
            }
            ExCommand::DiffOff { all } => {
                if all {
                    editor.diffoff_tab();
                } else {
                    editor.set_active_diff(false);
                }
                Ok(DispatchOutcome::Continue)
            }
            ExCommand::DiffSplit(path) => {
                self.exit_visual_on_focus_change();
                let left = editor.active_window_id();
                let right = editor.split_active(SplitAxis::Vertical, editor.splitright());
                editor.open_file(Path::new(&path))?;
                editor.enable_diff_pair(left, right);
                Ok(DispatchOutcome::Continue)
            }
            ExCommand::WindoDiffThis => {
                let wids = editor
                    .tabs()
                    .get(&editor.active_tab_id())
                    .cloned()
                    .unwrap_or_default();
                let orig = editor.active_window_id();
                for wid in wids {
                    editor.focus_window(wid);
                    editor.set_active_diff(true);
                }
                editor.focus_window(orig);
                Ok(DispatchOutcome::Continue)
            }
            ExCommand::SetScrollbind(val) => {
                let wid = editor.active_window_id();
                let target = val.unwrap_or_else(|| !editor.active_window().scrollbind);
                editor.set_window_scrollbind(wid, target);
                Ok(DispatchOutcome::Continue)
            }
            ExCommand::EditForce(path) => {
                self.exit_visual_on_focus_change();
                if let Some(p) = path {
                    editor.open_file(Path::new(&p))?;
                } else {
                    let bid = editor.active_buffer_id();
                    editor.reload_buffer_from_disk(bid)?;
                }
                self.sync_search_highlights(editor, None);
                Ok(DispatchOutcome::Continue)
            }
            ExCommand::QuitAll => {
                if editor.any_dirty() {
                    if self.confirm_on_ex {
                        self.start_confirm_prompt(ExCommand::QuitAll, editor);
                        Ok(DispatchOutcome::Continue)
                    } else {
                        Err(ModalError::DirtyBuffer)
                    }
                } else {
                    Ok(DispatchOutcome::Quit)
                }
            }
            ExCommand::ForceQuitAll => Ok(DispatchOutcome::Quit),
            ExCommand::WriteQuitAll => {
                let ids: Vec<BufferId> = editor.buffer_ids().collect();
                for bid in ids {
                    if editor.buffer(bid).is_some_and(Buffer::is_dirty)
                        && let Some(buf) = editor.buffer_mut(bid)
                    {
                        io::save_file(buf, None, false)?;
                    }
                }
                Ok(DispatchOutcome::Quit)
            }
            ExCommand::BufNext => {
                self.exit_visual_on_focus_change();
                editor.next_buffer();
                self.sync_search_highlights(editor, None);
                Ok(DispatchOutcome::Continue)
            }
            ExCommand::BufPrev => {
                self.exit_visual_on_focus_change();
                editor.prev_buffer();
                self.sync_search_highlights(editor, None);
                Ok(DispatchOutcome::Continue)
            }
            ExCommand::BufDelete { force } => {
                self.exit_visual_on_focus_change();
                let bid = editor.active_buffer_id();
                if !force && editor.active_buffer().is_dirty() {
                    if self.confirm_on_ex {
                        self.start_confirm_prompt(ExCommand::BufDelete { force: false }, editor);
                        return Ok(DispatchOutcome::Continue);
                    }
                    return Err(ModalError::DirtyBuffer);
                }
                editor.delete_buffer(bid, force)?;
                self.sync_search_highlights(editor, None);
                Ok(DispatchOutcome::Continue)
            }
            ExCommand::BufList => {
                let active_id = editor.active_buffer_id();
                let mut entries = Vec::new();
                for bid in editor.buffer_ids() {
                    if let Some(buf) = editor.buffer(bid) {
                        let marker = if bid == active_id { "%a" } else { "  " };
                        let dirty = if buf.is_dirty() { "+" } else { " " };
                        let ro = if buf.readonly() { "RO" } else { "  " };
                        let name = buf
                            .path()
                            .map_or_else(|| "[No Name]".to_owned(), |p| p.display().to_string());
                        entries.push(format!("{} {marker}{dirty}{ro} \"{name}\"", bid.0));
                    }
                }
                self.status_message = Some(entries.join(" | "));
                Ok(DispatchOutcome::Continue)
            }
            ExCommand::Substitute(spec) => self.execute_substitute_ex(spec, editor),
            ExCommand::Confirm(inner) => {
                if needs_confirm_prompt(&inner, editor) {
                    self.start_confirm_prompt(*inner, editor);
                    Ok(DispatchOutcome::Continue)
                } else {
                    self.execute_ex_command(*inner, editor)
                }
            }
            ExCommand::Help(topic) => Ok(DispatchOutcome::OpenHelp(topic)),
            ExCommand::SetOption(op) => {
                self.apply_set_option(op, editor);
                Ok(DispatchOutcome::Continue)
            }
        }
    }

    fn execute_substitute_ex(
        &mut self,
        spec: SubstituteSpec,
        editor: &mut EditorState,
    ) -> Result<DispatchOutcome, ModalError> {
        let outcome = ex::execute_substitute(
            editor,
            &spec,
            self.search_engine.last_pattern(),
            self.search_engine.options(),
        )?;
        if !spec.pattern.is_empty() {
            self.search_engine
                .set_last_pattern(spec.pattern.clone(), SearchDirection::Forward);
            self.last_search = Some(spec.pattern);
        }

        match outcome {
            SubstituteOutcome::Applied { message, .. }
            | SubstituteOutcome::CountOnly { message, .. } => {
                self.status_message = Some(message);
                clamp_cursor_to_normal_grapheme(editor);
                self.sync_search_highlights(editor, None);
                Ok(DispatchOutcome::Continue)
            }
            SubstituteOutcome::NeedsConfirm(session) => {
                if session.is_finished() {
                    return Ok(DispatchOutcome::Continue);
                }
                let prompt = session.prompt_message();
                let highlight = session.current_highlight();
                if let Some(cand) = session.current_candidate() {
                    let char_pos =
                        CharIdx(editor.active_buffer().rope().byte_to_char(cand.abs_start.0));
                    editor.set_cursor(char_pos);
                }
                editor.set_confirm_prompt(Some(prompt.clone()));
                editor.set_search_highlights(BTreeMap::new(), highlight);
                self.status_message = Some(prompt);
                self.pending_sub_confirm = Some(session);
                Ok(DispatchOutcome::Continue)
            }
        }
    }

    fn apply_set_option(&mut self, op: SetOptionOp, editor: &mut EditorState) {
        match op {
            SetOptionOp::Bool { option, value } => match option {
                BoolOption::Wrap => {
                    let next = value.unwrap_or_else(|| !editor.active_window().options.wrap);
                    editor.window_options_mut().wrap = next;
                    let opts = editor.active_window().options.clone();
                    editor.set_window_options(opts);
                }
                BoolOption::Number => {
                    let next = value.unwrap_or_else(|| !editor.active_window().options.number);
                    editor.window_options_mut().number = next;
                }
                BoolOption::Relativenumber => {
                    let next =
                        value.unwrap_or_else(|| !editor.active_window().options.relativenumber);
                    editor.window_options_mut().relativenumber = next;
                }
                BoolOption::IgnoreCase => {
                    let opts = self.search_engine.options_mut();
                    opts.ignorecase = value.unwrap_or(!opts.ignorecase);
                }
                BoolOption::SmartCase => {
                    let opts = self.search_engine.options_mut();
                    opts.smartcase = value.unwrap_or(!opts.smartcase);
                }
                BoolOption::HlSearch => {
                    let next = {
                        let opts = self.search_engine.options_mut();
                        let v = value.unwrap_or(!opts.hlsearch);
                        opts.hlsearch = v;
                        v
                    };
                    if !next {
                        self.search_engine.clear_highlight();
                        self.search_highlight_active = false;
                        self.last_current_match = None;
                        editor.clear_search_highlights();
                    } else {
                        self.search_engine.set_highlight_active(true);
                        self.search_highlight_active = self.search_engine.highlight_active();
                        self.sync_search_highlights(editor, self.last_current_match);
                    }
                }
                BoolOption::WrapScan => {
                    let opts = self.search_engine.options_mut();
                    opts.wrapscan = value.unwrap_or(!opts.wrapscan);
                }
                BoolOption::List => {
                    let next = value.unwrap_or_else(|| !editor.active_window().options.list);
                    editor.window_options_mut().list = next;
                }
                BoolOption::CursorLine => {
                    let next = value.unwrap_or_else(|| !editor.active_window().options.cursorline);
                    editor.window_options_mut().cursorline = next;
                }
                BoolOption::ScrollBind => {
                    let wid = editor.active_window_id();
                    let next = value.unwrap_or_else(|| !editor.active_window().scrollbind);
                    editor.set_window_scrollbind(wid, next);
                }
                BoolOption::ExpandTab => {
                    let bid = editor.active_buffer_id();
                    if let Some(buf) = editor.buffer_mut(bid) {
                        let next = value.unwrap_or(!buf.options().expandtab);
                        buf.options_mut().expandtab = next;
                    }
                }
                BoolOption::Confirm => {
                    self.confirm_on_ex = value.unwrap_or(!self.confirm_on_ex);
                }
                BoolOption::AutoRead => {
                    self.autoread = value.unwrap_or(!self.autoread);
                }
            },
            SetOptionOp::Number { option, value } => match option {
                NumberOption::TabStop => {
                    let clamped = u8::try_from(value).unwrap_or(64).clamp(1, 64);
                    editor.window_options_mut().tabstop = clamped;
                    let opts = editor.active_window().options.clone();
                    editor.set_window_options(opts);
                    let bid = editor.active_buffer_id();
                    if let Some(buf) = editor.buffer_mut(bid) {
                        buf.options_mut().tab_width = Some(clamped);
                    }
                }
                NumberOption::ShiftWidth => {
                    let clamped = u8::try_from(value).unwrap_or(64).clamp(1, 64);
                    let bid = editor.active_buffer_id();
                    if let Some(buf) = editor.buffer_mut(bid) {
                        buf.options_mut().shiftwidth = clamped;
                    }
                }
                NumberOption::ScrollOff => {
                    let clamped = u16::try_from(value).unwrap_or(u16::MAX);
                    editor.window_options_mut().scrolloff = clamped;
                    let opts = editor.active_window().options.clone();
                    editor.set_window_options(opts);
                }
            },
            SetOptionOp::IncCommand(mode) => {
                self.inccommand = mode;
            }
        }
    }

    fn start_confirm_prompt(&mut self, pending: ExCommand, editor: &mut EditorState) {
        let name = match &pending {
            ExCommand::Quit | ExCommand::QuitAll => editor
                .buffer_ids()
                .filter_map(|id| editor.buffer(id))
                .find(|b| b.is_dirty())
                .and_then(|b| b.path())
                .map(|p| p.display().to_string()),
            _ => editor
                .active_buffer()
                .path()
                .map(|p| p.display().to_string()),
        };
        let prompt = ConfirmPrompt::for_dirty_command(pending, name.as_deref());
        editor.set_confirm_prompt(Some(prompt.message.clone()));
        self.status_message = Some(prompt.message.clone());
        self.pending_confirm = Some(prompt);
    }

    fn handle_confirm_key_action(
        &mut self,
        key: KeyPress,
        editor: &mut EditorState,
    ) -> Result<DispatchOutcome, ModalError> {
        if let Some(prompt) = self.pending_confirm.take() {
            match ConfirmPrompt::handle_key(key) {
                Some(ConfirmChoice::Save) => {
                    editor.set_confirm_prompt(None);
                    match &prompt.pending {
                        ExCommand::Quit | ExCommand::QuitAll => {
                            let active_id = editor.active_buffer_id();
                            if editor.active_buffer().is_dirty() {
                                self.save_buffer(editor, None, false)?;
                            }
                            let ids: Vec<BufferId> = editor.buffer_ids().collect();
                            for bid in ids {
                                if bid != active_id
                                    && editor.buffer(bid).is_some_and(Buffer::is_dirty)
                                    && let Some(buf) = editor.buffer_mut(bid)
                                {
                                    io::save_file(buf, None, false)?;
                                }
                            }
                        }
                        _ => {
                            if editor.active_buffer().is_dirty() {
                                self.save_buffer(editor, None, false)?;
                            }
                        }
                    }
                    return self.execute_ex_command(prompt.pending, editor);
                }
                Some(ConfirmChoice::Discard) => {
                    editor.set_confirm_prompt(None);
                    let forced = ConfirmPrompt::discard_variant(&prompt.pending);
                    return self.execute_ex_command(forced, editor);
                }
                Some(ConfirmChoice::Cancel) => {
                    editor.set_confirm_prompt(None);
                    self.status_message = None;
                    return Ok(DispatchOutcome::Continue);
                }
                None => {
                    editor.set_confirm_prompt(Some(prompt.message.clone()));
                    self.pending_confirm = Some(prompt);
                    return Ok(DispatchOutcome::Continue);
                }
            }
        }

        if let Some(mut session) = self.pending_sub_confirm.take() {
            match session.handle_key(key) {
                ConfirmSubStep::Continue => {
                    let prompt = session.prompt_message();
                    let highlight = session.current_highlight();
                    if let Some(cand) = session.current_candidate() {
                        let char_pos =
                            CharIdx(editor.active_buffer().rope().byte_to_char(cand.abs_start.0));
                        editor.set_cursor(char_pos);
                    }
                    editor.set_confirm_prompt(Some(prompt.clone()));
                    editor.set_search_highlights(BTreeMap::new(), highlight);
                    self.status_message = Some(prompt);
                    self.pending_sub_confirm = Some(session);
                    return Ok(DispatchOutcome::Continue);
                }
                ConfirmSubStep::Done | ConfirmSubStep::Quit => {
                    editor.set_confirm_prompt(None);
                    editor.clear_search_highlights();
                    let outcome = session.commit(editor)?;
                    if let SubstituteOutcome::Applied { message, .. } = outcome {
                        self.status_message = Some(message);
                    }
                    clamp_cursor_to_normal_grapheme(editor);
                    self.sync_search_highlights(editor, None);
                    return Ok(DispatchOutcome::Continue);
                }
            }
        }

        Ok(DispatchOutcome::Continue)
    }

    fn on_cmdline_changed(&mut self, editor: &mut EditorState) {
        match self.cmdline_kind {
            CmdlineKind::Ex => {
                if self.inccommand == IncCommandMode::Split
                    && let Some(spec) = ex::parse_live_substitute(&self.cmdline)
                {
                    let (cur_row, _) = editor.cursor_row_byte_col();
                    let preview = ex::compute_substitute_preview_at(
                        editor.active_buffer(),
                        cur_row.0,
                        &spec,
                        self.search_engine.last_pattern(),
                        self.search_engine.options(),
                        32,
                    );
                    editor.set_substitute_preview(preview.map(|p| p.to_snapshot()));
                } else {
                    editor.set_substitute_preview(None);
                }
            }
            CmdlineKind::SearchForward | CmdlineKind::SearchBackward => {
                editor.set_substitute_preview(None);
                let dir = match self.cmdline_kind {
                    CmdlineKind::SearchForward => SearchDirection::Forward,
                    CmdlineKind::SearchBackward => SearchDirection::Backward,
                    CmdlineKind::Ex => unreachable!(),
                };
                if self.cmdline.is_empty() {
                    if let Some((orig_cursor, orig_top)) = self.search_engine.incsearch_origin() {
                        editor.set_cursor(orig_cursor);
                        editor.set_active_top_visual_row(orig_top);
                    }
                    editor.clear_search_highlights();
                    return;
                }
                let origin_byte = self.incsearch_origin_byte(editor);
                if let Ok(jump) = self.search_engine.preview_incsearch(
                    editor.active_buffer(),
                    origin_byte,
                    &self.cmdline,
                    dir,
                ) {
                    editor.set_cursor(jump.match_info.start_char);
                    if let Ok(regex) = search::compile_search_regex(
                        &self.cmdline,
                        self.search_engine.options(),
                        false,
                    ) {
                        let matches = search::find_all_matches(editor.active_buffer(), &regex);
                        let (hl, cur) = search::project_matches_to_highlights(
                            editor.active_buffer(),
                            &matches,
                            Some(jump.match_info),
                        );
                        editor.set_search_highlights(hl, cur);
                    }
                } else {
                    if let Some((orig_cursor, orig_top)) = self.search_engine.incsearch_origin() {
                        editor.set_cursor(orig_cursor);
                        editor.set_active_top_visual_row(orig_top);
                    }
                    editor.clear_search_highlights();
                }
            }
        }
    }

    fn incsearch_origin_byte(&self, editor: &EditorState) -> usize {
        let rope = editor.active_buffer().rope();
        let origin_char = self
            .search_engine
            .incsearch_origin()
            .map_or_else(|| editor.cursor(), |(c, _)| c);
        rope.char_to_byte(origin_char.0.min(rope.len_chars()))
    }

    fn step_cmdline_history(&mut self, older: bool, editor: &mut EditorState) {
        let history = match self.cmdline_kind {
            CmdlineKind::Ex => &self.ex_history,
            CmdlineKind::SearchForward | CmdlineKind::SearchBackward => {
                self.search_engine.history()
            }
        };
        if history.is_empty() {
            return;
        }
        if older {
            let next_idx = match self.history_cursor {
                None => {
                    self.history_draft = self.cmdline.clone();
                    history.len() - 1
                }
                Some(0) => 0,
                Some(idx) => idx - 1,
            };
            self.history_cursor = Some(next_idx);
            self.cmdline = history[next_idx].clone();
            self.cmdline_cursor = self.cmdline.len();
        } else {
            let Some(idx) = self.history_cursor else {
                return;
            };
            if idx + 1 < history.len() {
                let next_idx = idx + 1;
                self.history_cursor = Some(next_idx);
                self.cmdline = history[next_idx].clone();
                self.cmdline_cursor = self.cmdline.len();
            } else {
                self.history_cursor = None;
                self.cmdline = std::mem::take(&mut self.history_draft);
                self.cmdline_cursor = self.cmdline.len();
            }
        }
        self.on_cmdline_changed(editor);
    }

    fn cancel_command_mode(&mut self, editor: &mut EditorState) {
        self.grammar.search_count = None;
        self.cmdline.clear();
        self.cmdline_cursor = 0;
        self.history_cursor = None;
        self.history_draft.clear();
        editor.set_substitute_preview(None);

        if self.cmdline_kind == CmdlineKind::Ex {
            self.mode = Mode::Normal;
            return;
        }

        if let Some((orig_cursor, orig_top)) = self.search_engine.take_incsearch_origin() {
            editor.set_cursor(orig_cursor);
            editor.set_active_top_visual_row(orig_top);
        }
        if self.grammar.pending_op.is_some() {
            self.grammar.clear();
        }
        if let Some(vis) = self.saved_visual_for_search.take() {
            self.mode = Mode::Visual(vis.kind);
            self.visual = Some(vis);
        } else {
            self.mode = Mode::Normal;
        }
        self.cmdline_kind = CmdlineKind::Ex;
        self.sync_search_highlights(editor, self.last_current_match);
    }

    fn submit_command_mode(
        &mut self,
        editor: &mut EditorState,
    ) -> Result<DispatchOutcome, ModalError> {
        let raw = std::mem::take(&mut self.cmdline);
        self.cmdline_cursor = 0;
        self.history_cursor = None;
        self.history_draft.clear();
        editor.set_substitute_preview(None);

        let kind = self.cmdline_kind;
        self.cmdline_kind = CmdlineKind::Ex;
        let search_count = self.grammar.search_count.take().unwrap_or(1).max(1);

        if kind == CmdlineKind::Ex {
            self.mode = Mode::Normal;
            let trimmed = raw.trim();
            if !trimmed.is_empty() {
                self.last_ex = Some(trimmed.to_owned());
                if self.ex_history.last().is_none_or(|last| last != trimmed) {
                    self.ex_history.push(trimmed.to_owned());
                    if self.ex_history.len() > MAX_SEARCH_HISTORY {
                        let excess = self.ex_history.len() - MAX_SEARCH_HISTORY;
                        self.ex_history.drain(..excess);
                    }
                }
            }
            return match ExCommand::parse(&raw) {
                Ok(cmd) => self.execute_ex_command(cmd, editor),
                Err(err) => Err(err),
            };
        }

        let dir = match kind {
            CmdlineKind::SearchForward => SearchDirection::Forward,
            CmdlineKind::SearchBackward => SearchDirection::Backward,
            CmdlineKind::Ex => unreachable!(),
        };

        let origin = self.search_engine.take_incsearch_origin();
        if let Some((orig_cursor, _)) = origin {
            editor.set_cursor(orig_cursor);
        }
        let rope_len = editor.active_buffer().len_chars();
        let orig_cursor =
            origin.map_or_else(|| editor.cursor(), |(c, _)| CharIdx(c.0.min(rope_len)));
        let from_byte = editor
            .active_buffer()
            .rope()
            .char_to_byte(orig_cursor.0.min(rope_len));

        let search_count = self.take_operator_search_count(search_count);
        let search_res = self.search_engine.execute_search(
            editor.active_buffer(),
            from_byte,
            &raw,
            dir,
            search_count,
        );

        match search_res {
            Ok(jump) => {
                self.last_search = self.search_engine.last_pattern().map(str::to_owned);
                self.search_highlight_active = self.search_engine.highlight_active();
                self.last_current_match = Some(jump.match_info);
                self.finish_search_jump(editor, orig_cursor, jump, dir)
            }
            Err(err) => {
                if let Some((oc, orig_top)) = origin {
                    editor.set_cursor(oc);
                    editor.set_active_top_visual_row(orig_top);
                }
                if self.grammar.pending_op.is_some() {
                    self.grammar.clear();
                }
                if let Some(vis) = self.saved_visual_for_search.take() {
                    self.mode = Mode::Visual(vis.kind);
                    self.visual = Some(vis);
                } else {
                    self.mode = Mode::Normal;
                }
                self.search_highlight_active = self.search_engine.highlight_active();
                self.sync_search_highlights(editor, self.last_current_match);
                Err(err)
            }
        }
    }

    fn execute_repeat_search(
        &mut self,
        editor: &mut EditorState,
        reverse: bool,
        count: usize,
    ) -> Result<(), ModalError> {
        let orig_cursor = editor.cursor();
        let rope = editor.active_buffer().rope();
        let from_byte = rope.char_to_byte(orig_cursor.0.min(rope.len_chars()));
        let dir = if reverse {
            self.search_engine.last_dir().reversed()
        } else {
            self.search_engine.last_dir()
        };

        let count = self.take_operator_search_count(count);
        let res = self
            .search_engine
            .repeat_last(editor.active_buffer(), from_byte, reverse, count);

        match res {
            Ok(jump) => {
                self.last_search = self.search_engine.last_pattern().map(str::to_owned);
                self.search_highlight_active = self.search_engine.highlight_active();
                self.last_current_match = Some(jump.match_info);
                let _ = self.finish_search_jump(editor, orig_cursor, jump, dir)?;
                Ok(())
            }
            Err(err) => {
                if self.grammar.pending_op.is_some() {
                    self.grammar.clear();
                    self.mode = Mode::Normal;
                }
                Err(err)
            }
        }
    }

    fn execute_word_search(
        &mut self,
        editor: &mut EditorState,
        forward: bool,
        count: usize,
    ) -> Result<(), ModalError> {
        let orig_cursor = editor.cursor();
        let dir = if forward {
            SearchDirection::Forward
        } else {
            SearchDirection::Backward
        };
        let count = self.take_operator_search_count(count);
        let res = self.search_engine.search_word_under_cursor(
            editor.active_buffer(),
            orig_cursor,
            forward,
            count,
        );

        match res {
            Ok(jump) => {
                self.last_search = self.search_engine.last_pattern().map(str::to_owned);
                self.search_highlight_active = self.search_engine.highlight_active();
                self.last_current_match = Some(jump.match_info);
                let _ = self.finish_search_jump(editor, orig_cursor, jump, dir)?;
                Ok(())
            }
            Err(err) => {
                if self.grammar.pending_op.is_some() {
                    self.grammar.clear();
                    self.mode = Mode::Normal;
                }
                Err(err)
            }
        }
    }

    /// With a pending operator, folds the operator count into the search count
    /// (`2dn` == `d2n`), as Vim multiplies operator and motion counts.
    fn take_operator_search_count(&mut self, count: usize) -> usize {
        if self.grammar.pending_op.is_some() {
            let op_count = self.grammar.op_count.take().unwrap_or(1).max(1);
            count.max(1).saturating_mul(op_count)
        } else {
            count.max(1)
        }
    }

    fn finish_search_jump(
        &mut self,
        editor: &mut EditorState,
        orig_cursor: CharIdx,
        jump: SearchJump,
        dir: SearchDirection,
    ) -> Result<DispatchOutcome, ModalError> {
        if let Some(op) = self.grammar.pending_op.take() {
            let op_c = self.grammar.op_count.take().unwrap_or(1);
            let reg = self.grammar.pending_register.take();
            self.grammar.clear();
            self.saved_visual_for_search = None;
            self.mode = Mode::Normal;

            let target = jump.match_info.start_char;
            let (start, end) = if target >= orig_cursor {
                (orig_cursor, target)
            } else {
                (target, orig_cursor)
            };
            if start < end {
                let buf = editor.active_buffer();
                let (start_row, _) = char_idx_to_row_char_col(buf, start);
                let (end_row, _) = char_idx_to_row_char_col(buf, end);
                let range = ResolvedRange {
                    start,
                    end,
                    start_row,
                    end_row,
                    shape: RangeShape::Charwise,
                };
                self.apply_resolved_range_operator(editor, op, reg, op_c, None, range)?;
            }
            self.sync_search_highlights(editor, None);
            return Ok(DispatchOutcome::Continue);
        }

        if let Some(vis) = self.saved_visual_for_search.take() {
            self.mode = Mode::Visual(vis.kind);
            self.visual = Some(vis);
        } else if !self.mode.is_visual() {
            self.mode = Mode::Normal;
        }

        editor.set_cursor(jump.match_info.start_char);
        if !self.mode.is_visual() {
            clamp_cursor_to_normal_grapheme(editor);
        }
        if jump.wrapped {
            self.status_message = Some(match dir {
                SearchDirection::Forward => "search hit BOTTOM, continuing at TOP".to_owned(),
                SearchDirection::Backward => "search hit TOP, continuing at BOTTOM".to_owned(),
            });
        } else {
            self.status_message = None;
        }
        self.sync_search_highlights(editor, Some(jump.match_info));
        Ok(DispatchOutcome::Continue)
    }

    fn sync_search_highlights(&self, editor: &mut EditorState, current_match: Option<SearchMatch>) {
        if !self.search_engine.highlight_active() {
            editor.clear_search_highlights();
            return;
        }
        let (hl, cur) = self
            .search_engine
            .project_highlights(editor.active_buffer(), current_match);
        editor.set_search_highlights(hl, cur);
    }

    fn loclist_owner_window(&self, editor: &EditorState) -> WindowId {
        match editor.active_window().qf_kind {
            Some(QfWindowKind::Location(origin)) => origin,
            _ => editor.active_window_id(),
        }
    }

    fn jump_qf_from_ex(
        &mut self,
        editor: &mut EditorState,
        _kind: QfWindowKind,
        entry: &ruvi_core::quickfix::QuickfixEntry,
    ) -> Result<(), ModalError> {
        if editor.active_window().qf_kind.is_some() {
            let qf_win_id = editor.active_window_id();
            let origin = editor.active_window().qf_origin_window;
            let active_tab_wids = editor
                .tabs()
                .get(&editor.active_tab_id())
                .cloned()
                .unwrap_or_default();
            if let Some(target) = origin
                .filter(|&id| id != qf_win_id && active_tab_wids.contains(&id))
                .or_else(|| {
                    active_tab_wids.into_iter().find(|&id| {
                        id != qf_win_id && editor.window(id).is_some_and(|w| w.qf_kind.is_none())
                    })
                })
            {
                editor.focus_window(target);
            }
        }
        editor.jump_to_quickfix_entry(entry)?;
        Ok(())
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
            Err(io_err) => Err(ModalError::Io(io_err)),
        }
    }

    fn enter_insert(&mut self, pos: InsertPos, editor: &mut EditorState) -> Result<(), ModalError> {
        let (row, cur_char_col) = cursor_row_char_col(editor);
        let orig_cursor = editor.cursor();
        let gid = editor.next_active_undo_group_id();

        self.mode = Mode::Insert;
        self.insert_undo_group = Some(gid);
        self.pending_autoindent_row = None;
        self.status_message = None;
        self.motion_state.curswant = None;
        self.motion_state.visual_curswant = None;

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
        let gid = self.insert_undo_group.take();
        let insert_kind = self.active_insert_kind.take();
        let mut insert_keys = std::mem::take(&mut self.active_insert_keys);
        let insert_text = std::mem::take(&mut self.active_insert_text);

        if let Some(ActiveInsertKind::Normal { pos, count }) = insert_kind
            && count > 1
        {
            let typed_end = insert_keys
                .iter()
                .rposition(|&k| {
                    k == KeyPress::new(KeyCode::Esc, KeyModifiers::NONE) || k == KeyPress::ctrl('[')
                })
                .unwrap_or(insert_keys.len());
            let typed_keys = &insert_keys[..typed_end];
            let saved_replaying = self.replaying_dot;
            self.mode = Mode::Insert;
            self.insert_undo_group = gid;
            self.replaying_dot = true;
            for _ in 1..count {
                if matches!(pos, InsertPos::NewLineBelow | InsertPos::NewLineAbove) {
                    self.enter_insert_newline_step(editor, gid)?;
                }
                for &kp in typed_keys {
                    let ctx = build_scope_ctx(editor);
                    let actions = self.handle_key(kp, &ctx);
                    for a in actions {
                        self.dispatch_action(a, editor)?;
                    }
                }
            }
            self.replaying_dot = saved_replaying;
            self.insert_undo_group = None;
        }

        let ai_row = self.pending_autoindent_row.take();
        self.mode = Mode::Normal;

        if !insert_text.is_empty() && !self.replaying_dot {
            self.last_inserted = Some(insert_text.clone());
        }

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

        // Handle Block `I` / `A` / `c` replication across `min_row + 1 ..= max_row`
        if let Some(ActiveInsertKind::BlockInsert(mut session)) = insert_kind {
            self.finish_block_insert(editor, &session, &insert_text, gid)?;
            if !self.replaying_dot {
                if !insert_keys
                    .iter()
                    .any(|k| *k == KeyPress::new(KeyCode::Esc, KeyModifiers::NONE))
                {
                    insert_keys.push(KeyPress::new(KeyCode::Esc, KeyModifiers::NONE));
                }
                session.keys = insert_keys;
                let op = if session.is_change {
                    VisualRepeatOp::BlockChange { keys: session.keys }
                } else {
                    VisualRepeatOp::BlockInsert {
                        after: session.after,
                        want_eol: session.want_eol,
                        keys: session.keys,
                    }
                };
                self.last_change = Some(RepeatableEdit::VisualEdit {
                    kind: VisualKind::Block,
                    row_span: session.max_row.saturating_sub(session.min_row),
                    col_span: session.max_dcol.saturating_sub(session.min_dcol) + 1,
                    op,
                });
            }
            return Ok(());
        }

        if !self.replaying_dot
            && let Some(kind) = insert_kind
        {
            if !insert_keys
                .iter()
                .any(|k| *k == KeyPress::new(KeyCode::Esc, KeyModifiers::NONE))
            {
                insert_keys.push(KeyPress::new(KeyCode::Esc, KeyModifiers::NONE));
            }
            self.last_change = Some(match kind {
                ActiveInsertKind::Normal { pos, count } => RepeatableEdit::InsertSession {
                    pos,
                    count,
                    keys: insert_keys,
                },
                ActiveInsertKind::ChangeTarget {
                    register,
                    count,
                    target,
                } => RepeatableEdit::ChangeTarget {
                    register,
                    count,
                    target,
                    keys: insert_keys,
                },
                ActiveInsertKind::SubstituteChars { register, count } => {
                    RepeatableEdit::SubstituteChars {
                        register,
                        count,
                        keys: insert_keys,
                    }
                }
                ActiveInsertKind::SubstituteLines { register, count } => {
                    RepeatableEdit::SubstituteLines {
                        register,
                        count,
                        keys: insert_keys,
                    }
                }
                ActiveInsertKind::VisualChange {
                    kind: vkind,
                    row_span,
                    col_span,
                } => RepeatableEdit::VisualEdit {
                    kind: vkind,
                    row_span,
                    col_span,
                    op: VisualRepeatOp::Change { keys: insert_keys },
                },
                ActiveInsertKind::BlockInsert(_) => unreachable!(),
            });
        }

        let (row, cur_char_col) = cursor_row_char_col(editor);
        let lg = LineGraphemes::for_line(editor.active_buffer(), row);
        let g_col = lg.char_col_to_grapheme(cur_char_col);
        let new_g = g_col.saturating_sub(1).min(lg.max_normal_grapheme());
        let new_char_col = lg.grapheme_to_char_col(new_g, false);
        set_cursor_row_char_col(editor, row, new_char_col);
        self.motion_state.curswant = Some(current_display_col(editor));
        Ok(())
    }

    fn enter_insert_newline_step(
        &mut self,
        editor: &mut EditorState,
        gid: Option<UndoGroupId>,
    ) -> Result<(), ModalError> {
        let (row, _) = cursor_row_char_col(editor);
        if self.pending_autoindent_row == Some(row)
            && is_line_all_vim_blank(editor.active_buffer(), row)
        {
            let buf = editor.active_buffer();
            let line_start_char = buf.rope().line_to_char(row);
            let content_chars = line_content_char_len(buf, row);
            if content_chars > 0 {
                let sb = buf.rope().char_to_byte(line_start_char);
                let eb = buf.rope().char_to_byte(line_start_char + content_chars);
                let cs = ChangeSet::single(Edit::new(ByteIdx(sb), ByteIdx(eb), ""), buf.rope())?;
                let tx = Transaction::new(
                    cs,
                    Some(editor.cursor()),
                    Some(CharIdx(line_start_char)),
                    gid,
                    TxOrigin::InsertGroup,
                );
                editor.commit_active(tx)?;
            }
        }
        let orig_cursor = editor.cursor();
        let (cur_row, _) = cursor_row_char_col(editor);
        let buf = editor.active_buffer();
        let indent = leading_indent_string(buf, cur_row);
        let line_start_char = buf.rope().line_to_char(cur_row);
        let content_chars = line_content_char_len(buf, cur_row);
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
            gid,
            TxOrigin::InsertGroup,
        );
        editor.commit_active(tx)?;
        self.pending_autoindent_row = if indent.is_empty() {
            None
        } else {
            Some(cur_row + 1)
        };
        Ok(())
    }

    fn finish_block_insert(
        &mut self,
        editor: &mut EditorState,
        session: &BlockInsertSession,
        fallback_text: &str,
        gid: Option<UndoGroupId>,
    ) -> Result<(), ModalError> {
        let buf = editor.active_buffer();
        let rope = buf.rope();
        let tabstop = editor.active_window().options.tabstop;
        let min_row_content = line_content_char_len(buf, session.min_row);
        let min_row_cur_col = cursor_row_char_col(editor).1;
        let inserted = if min_row_cur_col >= session.anchor_char_on_min_row
            && min_row_cur_col <= min_row_content
        {
            let start_c = rope.line_to_char(session.min_row) + session.anchor_char_on_min_row;
            let end_c = rope.line_to_char(session.min_row) + min_row_cur_col;
            rope.slice(start_c..end_c).to_string()
        } else {
            fallback_text.to_owned()
        };

        if !inserted.is_empty() && session.max_row > session.min_row {
            let mut edits = Vec::new();
            for r in (session.min_row + 1)..=session.max_row.min(buf.len_lines().saturating_sub(1))
            {
                let lg = LineGraphemes::for_line(buf, r);
                let line_w = lg.total_display_width(tabstop);
                if session.after {
                    if session.want_eol {
                        let eol_char = rope.line_to_char(r) + line_content_char_len(buf, r);
                        let eol_byte = rope.char_to_byte(eol_char);
                        edits.push(Edit::new(
                            ByteIdx(eol_byte),
                            ByteIdx(eol_byte),
                            inserted.clone(),
                        ));
                    } else {
                        let target_dcol = session.max_dcol + 1;
                        if line_w < target_dcol {
                            let eol_char = rope.line_to_char(r) + line_content_char_len(buf, r);
                            let eol_byte = rope.char_to_byte(eol_char);
                            let pad = " ".repeat(target_dcol - line_w);
                            edits.push(Edit::new(
                                ByteIdx(eol_byte),
                                ByteIdx(eol_byte),
                                format!("{pad}{inserted}"),
                            ));
                        } else {
                            let col = display_col_to_insert_char_col(&lg, target_dcol, tabstop);
                            let ins_byte = rope.char_to_byte(rope.line_to_char(r) + col);
                            edits.push(Edit::new(
                                ByteIdx(ins_byte),
                                ByteIdx(ins_byte),
                                inserted.clone(),
                            ));
                        }
                    }
                } else {
                    if line_w < session.min_dcol {
                        continue;
                    }
                    let col = display_col_to_insert_char_col(&lg, session.min_dcol, tabstop);
                    let ins_byte = rope.char_to_byte(rope.line_to_char(r) + col);
                    edits.push(Edit::new(
                        ByteIdx(ins_byte),
                        ByteIdx(ins_byte),
                        inserted.clone(),
                    ));
                }
            }
            if !edits.is_empty() {
                let orig_cur = editor.cursor();
                let cs = ChangeSet::from_edits(edits, rope)?;
                let tx = Transaction::new(
                    cs,
                    Some(orig_cur),
                    Some(orig_cur),
                    gid,
                    TxOrigin::InsertGroup,
                );
                editor.commit_active(tx)?;
            }
        }

        if session.is_change {
            let min_lg = LineGraphemes::for_line(editor.active_buffer(), session.min_row);
            let cur_col = if inserted.is_empty() {
                let g = min_lg.display_col_to_grapheme(session.min_dcol, tabstop);
                min_lg.grapheme_to_char_col(g, false)
            } else {
                let end_col = session.anchor_char_on_min_row + inserted.chars().count();
                let g = min_lg
                    .char_col_to_grapheme(end_col)
                    .saturating_sub(1)
                    .min(min_lg.max_normal_grapheme());
                min_lg.grapheme_to_char_col(g, false)
            };
            set_cursor_row_char_col(editor, session.min_row, cur_col);
            clamp_cursor_to_normal_grapheme(editor);
        } else {
            // Cursor lands on `min_row` at `min_dcol` (top-left of block, matching Vim)
            let min_lg = LineGraphemes::for_line(editor.active_buffer(), session.min_row);
            let g = min_lg.display_col_to_grapheme(session.min_dcol, tabstop);
            let target_col = min_lg.grapheme_to_char_col(g, false);
            set_cursor_row_char_col(editor, session.min_row, target_col);
            clamp_cursor_to_normal_grapheme(editor);
        }
        self.motion_state.curswant = Some(current_display_col(editor));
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
        self.motion_state.curswant = None;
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
        self.motion_state.curswant = None;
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
                .all(motions::is_vim_blank);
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
            let prefix: String = indent.chars().take(clamped_col).collect();
            let end_char = line_start_char + indent_chars;
            let end_b = rope.char_to_byte(end_char);
            let rep = format!("\n{prefix}");
            let has_trailing_non_blank = !rope
                .line(row)
                .chars()
                .take(content_len)
                .skip(indent_chars)
                .all(motions::is_vim_blank);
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
        self.motion_state.curswant = None;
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
        let deleted_text = lg.line_text[start_b..end_b].to_owned();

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
        editor.delete_to_register(
            None,
            RegisterEntry {
                text: deleted_text,
                kind: RegisterKind::Charwise,
                block_width: None,
            },
            false,
        );
        self.motion_state.curswant = Some(current_display_col(editor));
        Ok(())
    }

    fn delete_chars_before_cursor(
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
        if g_col == 0 {
            return Ok(());
        }
        let del_count = count.min(g_col);
        let start_g = g_col - del_count;
        let rope = buf.rope();
        let line_start_byte = rope.line_to_byte(row);
        let line_start_char = rope.line_to_char(row);
        let (sb, _) = lg.grapheme_byte_range(start_g);
        let (_, eb) = lg.grapheme_byte_range(g_col - 1);
        let deleted = lg.line_text[sb..eb].to_owned();
        let new_cursor = CharIdx(line_start_char + lg.grapheme_char_start(start_g));

        let cs = ChangeSet::single(
            Edit::new(
                ByteIdx(line_start_byte + sb),
                ByteIdx(line_start_byte + eb),
                "",
            ),
            rope,
        )?;
        let tx = Transaction::new(
            cs,
            Some(editor.cursor()),
            Some(new_cursor),
            None,
            TxOrigin::User,
        );
        editor.commit_active(tx)?;
        editor.delete_to_register(
            None,
            RegisterEntry {
                text: deleted,
                kind: RegisterKind::Charwise,
                block_width: None,
            },
            false,
        );
        self.motion_state.curswant = Some(current_display_col(editor));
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
        ("<leader>z", Action::FoldToggle(1), "Toggle [Z]fold"),
        ("<leader>Z", Action::FoldCloseAll, "Close all folds"),
        ("<leader>O", Action::FoldOpenAll, "Open all folds"),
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

    for vkind in [VisualKind::Char, VisualKind::Line, VisualKind::Block] {
        let vis_scope = KeyScope::Global(Mode::Visual(vkind));
        for (notation, dir, desc) in [
            ("<C-Left>", Direction::Left, "Focus left window"),
            ("<C-Down>", Direction::Down, "Focus lower window"),
            ("<C-Up>", Direction::Up, "Focus upper window"),
            ("<C-Right>", Direction::Right, "Focus right window"),
        ] {
            registry
                .bind_notation(vis_scope.clone(), notation, Action::FocusWindow(dir), desc)
                .expect("built-in default visual key notation must be valid");
        }
    }

    registry
        .bind_notation(
            KeyScope::ModeFiletype {
                mode: Mode::Normal,
                filetype: "qf".into(),
            },
            "<CR>",
            Action::QuickfixSelectCurrent,
            "Jump to quickfix/location entry",
        )
        .expect("built-in qf <CR> key notation must be valid");

    // Rue's which-key groups. A group only shows once something is bound under it.
    for (prefix, label) in [
        ("<leader>s", "[S]earch"),
        ("<leader>t", "[T]erminal"),
        ("<leader>o", "[O]pencode"),
        ("<leader>a", "[A]ntigravity"),
        ("<leader>u", "[U]I toggle"),
        ("<leader>h", "Git [H]unk"),
        ("gr", "LSP Actions"),
    ] {
        registry
            .set_group_label(prefix, label)
            .expect("built-in group notation must be valid");
    }
}

fn build_scope_ctx(editor: &EditorState) -> ScopeContext {
    let mut ctx = ScopeContext::new(editor.active_buffer_id());
    if let Some(ft) = editor.active_buffer().filetype() {
        ctx = ctx.with_filetype(ft);
    }
    ctx
}

fn map_layout_error(err: LayoutError) -> ModalError {
    match err {
        LayoutError::CannotCloseLastWindow => ModalError::CannotCloseLastWindow,
        other => ModalError::Layout(other),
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

fn needs_confirm_prompt(cmd: &ExCommand, editor: &EditorState) -> bool {
    match cmd {
        ExCommand::Quit => {
            editor.active_tab_window_count() <= 1 && editor.tab_count() <= 1 && editor.any_dirty()
        }
        ExCommand::QuitAll => editor.any_dirty(),
        ExCommand::BufDelete { force: false } | ExCommand::Edit(_) => {
            editor.active_buffer().is_dirty()
        }
        ExCommand::Confirm(inner) => needs_confirm_prompt(inner, editor),
        _ => false,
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
        KeyCode::Up if !key.modifiers.ctrl && !key.modifiers.alt => {
            Some(Action::CommandHistory { older: true })
        }
        KeyCode::Down if !key.modifiers.ctrl && !key.modifiers.alt => {
            Some(Action::CommandHistory { older: false })
        }
        KeyCode::Char(ch) if !key.modifiers.ctrl && !key.modifiers.alt && !ch.is_control() => {
            Some(Action::CommandInput(ch))
        }
        _ => None,
    }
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

fn toggle_case_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        if ch.is_lowercase() {
            for uc in ch.to_uppercase() {
                out.push(uc);
            }
        } else if ch.is_uppercase() {
            for lc in ch.to_lowercase() {
                out.push(lc);
            }
        } else {
            out.push(ch);
        }
    }
    out
}

fn record_visual_marks(editor: &mut EditorState, anchor: CharIdx, cursor: CharIdx) {
    let bid = editor.active_buffer_id();
    let Some(buf) = editor.buffer_mut(bid) else {
        return;
    };
    let s = anchor.min(cursor);
    let e = anchor.max(cursor);
    let (sr, sc) = char_idx_to_row_char_col(buf, s);
    let (er, ec) = char_idx_to_row_char_col(buf, e);
    let sb = buf.rope().line_to_byte(sr) + {
        let line = buf.rope().line(sr);
        line.chars().take(sc).map(char::len_utf8).sum::<usize>()
    };
    let eb = buf.rope().line_to_byte(er) + {
        let line = buf.rope().line(er);
        line.chars().take(ec).map(char::len_utf8).sum::<usize>()
    };
    let ls_b = buf.rope().line_to_byte(sr);
    let le_b = buf.rope().line_to_byte(er);
    buf.set_mark(
        '<',
        ruvi_core::coords::BufferPoint::new(BufferRow(sr), sb - ls_b),
    );
    buf.set_mark(
        '>',
        ruvi_core::coords::BufferPoint::new(BufferRow(er), eb - le_b),
    );
}

fn visual_linear_range(
    buf: &Buffer,
    kind: VisualKind,
    anchor: CharIdx,
    cursor: CharIdx,
) -> ResolvedRange {
    let rope = buf.rope();
    let s = anchor.min(cursor);
    let e = anchor.max(cursor);
    let (sr, _) = char_idx_to_row_char_col(buf, s);
    let (er, ec) = char_idx_to_row_char_col(buf, e);
    match kind {
        VisualKind::Line => linewise_range(buf, sr, er),
        VisualKind::Char => {
            let lg = LineGraphemes::for_line(buf, er);
            let end_char = if lg.is_empty() {
                // Selecting an empty line in Visual Char includes its newline if not last line
                if er + 1 < rope.len_lines() {
                    CharIdx(rope.line_to_char(er + 1))
                } else {
                    e
                }
            } else {
                let g = lg.char_col_to_grapheme(ec).min(lg.max_normal_grapheme());
                CharIdx(rope.line_to_char(er) + lg.grapheme_char_end(g))
            };
            ResolvedRange {
                start: s,
                end: end_char.max(s),
                start_row: sr,
                end_row: er,
                shape: RangeShape::Charwise,
            }
        }
        VisualKind::Block => linewise_range(buf, sr, er),
    }
}

#[derive(Clone, Debug)]
struct BlockGeometry {
    min_row: usize,
    max_row: usize,
    min_dcol: usize,
    max_dcol: usize,
    want_eol: bool,
}

fn compute_block_geometry(
    buf: &Buffer,
    anchor: CharIdx,
    cursor: CharIdx,
    want_eol: bool,
    tabstop: u8,
) -> BlockGeometry {
    let (a_row, a_ccol) = char_idx_to_row_char_col(buf, anchor);
    let (c_row, c_ccol) = char_idx_to_row_char_col(buf, cursor);
    let a_lg = LineGraphemes::for_line(buf, a_row);
    let c_lg = LineGraphemes::for_line(buf, c_row);
    let (a_ds, a_de) = if a_lg.is_empty() {
        (0, 1)
    } else {
        let g = a_lg
            .char_col_to_grapheme(a_ccol)
            .min(a_lg.max_normal_grapheme());
        a_lg.grapheme_display_bounds(g, tabstop)
    };
    let (c_ds, c_de) = if c_lg.is_empty() {
        (0, 1)
    } else {
        let g = c_lg
            .char_col_to_grapheme(c_ccol)
            .min(c_lg.max_normal_grapheme());
        c_lg.grapheme_display_bounds(g, tabstop)
    };
    let min_dcol = a_ds.min(c_ds);
    let max_dcol = if want_eol {
        let mut max_w = a_de.max(c_de).saturating_sub(1);
        for r in a_row.min(c_row)..=a_row.max(c_row) {
            let w = LineGraphemes::for_line(buf, r).total_display_width(tabstop);
            max_w = max_w.max(w.saturating_sub(1));
        }
        max_w.max(min_dcol)
    } else {
        a_de.saturating_sub(1)
            .max(c_de.saturating_sub(1))
            .max(min_dcol)
    };
    BlockGeometry {
        min_row: a_row.min(c_row),
        max_row: a_row.max(c_row),
        min_dcol,
        max_dcol,
        want_eol,
    }
}

fn block_row_byte_span(
    lg: &LineGraphemes,
    min_dcol: usize,
    max_dcol: usize,
    tabstop: u8,
) -> Option<(usize, usize)> {
    if lg.is_empty() {
        return None;
    }
    let mut start_b = None;
    let mut end_b = None;
    for g in 0..lg.len() {
        let (ds, de) = lg.grapheme_display_bounds(g, tabstop);
        if de > ds && ds <= max_dcol && de > min_dcol {
            let (bs, be) = lg.grapheme_byte_range(g);
            if start_b.is_none() {
                start_b = Some(bs);
            }
            end_b = Some(be);
        }
    }
    Some((start_b?, end_b?))
}

fn extract_block_entry(buf: &Buffer, geom: &BlockGeometry, tabstop: u8) -> RegisterEntry {
    let mut rows_text = Vec::new();
    for r in geom.min_row..=geom.max_row {
        let lg = LineGraphemes::for_line(buf, r);
        if let Some((sb, eb)) = block_row_byte_span(&lg, geom.min_dcol, geom.max_dcol, tabstop) {
            rows_text.push(lg.line_text[sb..eb].to_owned());
        } else {
            rows_text.push(String::new());
        }
    }
    RegisterEntry {
        text: rows_text.join("\n"),
        kind: RegisterKind::Blockwise,
        block_width: Some(geom.max_dcol.saturating_sub(geom.min_dcol) + 1),
    }
}

fn display_col_to_insert_char_col(lg: &LineGraphemes, target_dcol: usize, tabstop: u8) -> usize {
    if lg.is_empty() {
        return 0;
    }
    for g in 0..lg.len() {
        let (ds, de) = lg.grapheme_display_bounds(g, tabstop);
        if ds >= target_dcol || de > target_dcol {
            return lg.grapheme_char_start(g);
        }
    }
    lg.total_chars
}

/// `zc`/`zo`/`za` outcome: `E490` when the cursor line has no fold.
const fn fold_result(found: bool) -> Result<DispatchOutcome, ModalError> {
    if found {
        Ok(DispatchOutcome::Continue)
    } else {
        Err(ModalError::NoFoldFound)
    }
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

        let actions = press_notation_collect(&mut engine, "<leader>uw", &base_ctx);
        assert_eq!(actions, vec![Action::ToggleWrap]);
        for (keys, action) in [
            ("<leader>z", Action::FoldToggle(1)),
            ("<leader>Z", Action::FoldCloseAll),
            ("<leader>O", Action::FoldOpenAll),
        ] {
            assert_eq!(
                press_notation_collect(&mut engine, keys, &base_ctx),
                vec![action]
            );
        }
        assert!(engine.pending_timeout().is_none());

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

        let flushed = engine.on_timeout();
        assert_eq!(flushed, vec![Action::Custom(CommandId::new("short"))]);
        assert!(engine.pending_timeout().is_none());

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

        press_seq(&mut engine, &mut editor, "4l");
        assert_eq!(editor.cursor_row_byte_col(), (BufferRow(0), 4));
        press_seq(&mut engine, &mut editor, "j");
        assert_eq!(editor.cursor_row_byte_col(), (BufferRow(1), 0));
        press_seq(&mut engine, &mut editor, "j");
        assert_eq!(editor.cursor_row_byte_col(), (BufferRow(2), 4));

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

        let mut ed2 = editor_with("  bcdef\na\n  xyz123");
        press_seq(&mut engine, &mut ed2, "5ljgg");
        assert_eq!(ed2.cursor_row_byte_col(), (BufferRow(0), 5));
        press_seq(&mut engine, &mut ed2, "G");
        assert_eq!(ed2.cursor_row_byte_col(), (BufferRow(2), 5));
        press_seq(&mut engine, &mut ed2, "2gg");
        assert_eq!(ed2.cursor_row_byte_col(), (BufferRow(1), 0));
        press_seq(&mut engine, &mut ed2, "99G");
        assert_eq!(ed2.cursor_row_byte_col(), (BufferRow(2), 5));

        let mut ed3 = editor_with("   ");
        press_seq(&mut engine, &mut ed3, "^");
        assert_eq!(ed3.cursor_row_byte_col(), (BufferRow(0), 2));
    }

    #[test]
    fn word_motions_w_b_e_match_neovim() {
        let mut engine = ModalEngine::new();

        let mut ed = editor_with("foo.bar_baz + qux");
        press_seq(&mut engine, &mut ed, "w");
        assert_eq!(ed.cursor_row_byte_col(), (BufferRow(0), 3));
        press_seq(&mut engine, &mut ed, "w");
        assert_eq!(ed.cursor_row_byte_col(), (BufferRow(0), 4));
        press_seq(&mut engine, &mut ed, "w");
        assert_eq!(ed.cursor_row_byte_col(), (BufferRow(0), 12));
        press_seq(&mut engine, &mut ed, "w");
        assert_eq!(ed.cursor_row_byte_col(), (BufferRow(0), 14));
        press_seq(&mut engine, &mut ed, "w");
        assert_eq!(ed.cursor_row_byte_col(), (BufferRow(0), 16));

        press_seq(&mut engine, &mut ed, "b");
        assert_eq!(ed.cursor_row_byte_col(), (BufferRow(0), 14));
        press_seq(&mut engine, &mut ed, "b");
        assert_eq!(ed.cursor_row_byte_col(), (BufferRow(0), 12));
        press_seq(&mut engine, &mut ed, "b");
        assert_eq!(ed.cursor_row_byte_col(), (BufferRow(0), 4));

        let mut ed2 = editor_with("abc\n\n   def");
        press_seq(&mut engine, &mut ed2, "w");
        assert_eq!(ed2.cursor_row_byte_col(), (BufferRow(1), 0));
        press_seq(&mut engine, &mut ed2, "w");
        assert_eq!(ed2.cursor_row_byte_col(), (BufferRow(2), 3));
        press_seq(&mut engine, &mut ed2, "b");
        assert_eq!(ed2.cursor_row_byte_col(), (BufferRow(1), 0));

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

        press_seq(&mut engine, &mut editor, "ohello<Esc>");
        assert_eq!(editor.active_buffer().rope().to_string(), "  abc\n  hello");
        assert_eq!(editor.cursor_row_byte_col(), (BufferRow(1), 6));
        assert_eq!(editor.active_buffer().undo_depth(), 1);
        assert!(engine.insert_undo_group().is_none());

        editor.undo_active().unwrap();
        assert_eq!(editor.active_buffer().rope().to_string(), "  abc");
        assert_eq!(editor.cursor_row_byte_col(), (BufferRow(0), 0));

        let mut ed2 = editor_with("  abc");
        press_seq(&mut engine, &mut ed2, "Oxy<Esc>");
        assert_eq!(ed2.active_buffer().rope().to_string(), "  xy\n  abc");
        assert_eq!(ed2.cursor_row_byte_col(), (BufferRow(0), 3));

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

        press_seq(&mut engine, &mut editor, ":q");
        let err = engine
            .execute_action(Action::SubmitCommand, &mut editor)
            .unwrap_err();
        assert!(matches!(err, ModalError::DirtyBuffer));
        assert!(engine.status_message().is_some());

        press_seq(&mut engine, &mut editor, ":q!");
        assert_eq!(engine.cmdline_snapshot().unwrap().text, "q!");
        let out = engine
            .execute_action(Action::SubmitCommand, &mut editor)
            .unwrap();
        assert_eq!(out, DispatchOutcome::Quit);
        assert_eq!(out.exit_code(), Some(0));

        press_seq(&mut engine, &mut editor, ":cq");
        let out = engine
            .execute_action(Action::SubmitCommand, &mut editor)
            .unwrap();
        assert_eq!(out, DispatchOutcome::CQuit);
        assert_eq!(out.exit_code(), Some(1));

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

        let mut ed = editor_with("   abc");
        press_seq(&mut engine, &mut ed, "IX<Esc>");
        assert_eq!(ed.active_buffer().rope().to_string(), "   Xabc");
        assert_eq!(ed.cursor_row_byte_col(), (BufferRow(0), 3));

        let mut ws_only = editor_with("   ");
        press_seq(&mut engine, &mut ws_only, "IX<Esc>");
        assert_eq!(ws_only.active_buffer().rope().to_string(), "   X");
        assert_eq!(ws_only.cursor_row_byte_col(), (BufferRow(0), 3));

        let mut empty = editor_with("");
        press_seq(&mut engine, &mut empty, "i<Esc>");
        assert_eq!(empty.cursor(), CharIdx(0));
        press_seq(&mut engine, &mut empty, "aZ<Esc>");
        assert_eq!(empty.active_buffer().rope().to_string(), "Z");
        assert_eq!(empty.cursor(), CharIdx(0));

        let mut cr_ed = editor_with("   abc");
        press_seq(&mut engine, &mut cr_ed, "li<CR>X<Esc>");
        assert_eq!(cr_ed.active_buffer().rope().to_string(), " \n Xabc");
        assert_eq!(cr_ed.cursor_row_byte_col(), (BufferRow(1), 1));

        let mut bs_ed = editor_with("abc\ndef");
        let mut bs_engine = ModalEngine::new();
        press_seq(&mut bs_engine, &mut bs_ed, "ji<BS><Esc>");
        assert_eq!(bs_ed.active_buffer().rope().to_string(), "abcdef");
        assert_eq!(bs_ed.cursor_row_byte_col(), (BufferRow(0), 2));

        let mut utf_ed = editor_with("a🦀b c");
        press_seq(&mut engine, &mut utf_ed, "w");
        assert_eq!(utf_ed.cursor(), CharIdx(1));
        press_seq(&mut engine, &mut utf_ed, "e");
        assert_eq!(utf_ed.cursor(), CharIdx(2));
        press_seq(&mut engine, &mut utf_ed, "b");
        assert_eq!(utf_ed.cursor(), CharIdx(1));
        press_seq(&mut engine, &mut utf_ed, "w");
        assert_eq!(utf_ed.cursor(), CharIdx(2));
        press_seq(&mut engine, &mut utf_ed, "x");
        assert_eq!(utf_ed.active_buffer().rope().to_string(), "a🦀 c");
        assert_eq!(utf_ed.cursor(), CharIdx(2));
        press_seq(&mut engine, &mut utf_ed, "ha!<Esc>");
        assert_eq!(utf_ed.active_buffer().rope().to_string(), "a🦀! c");
        assert_eq!(utf_ed.cursor(), CharIdx(2));
    }

    #[test]
    fn command_mode_editing_wq_noh_and_state_snapshot() {
        let mut engine = ModalEngine::new();
        let mut editor = editor_with("hello");
        engine.set_search_highlight_active(true);
        assert!(engine.search_highlight_active());

        assert!(engine.handle_paste("ignored".to_owned()).is_empty());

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

        assert!(engine.handle_key(KeyPress::char('5'), &c).is_empty());
        assert!(engine.handle_key(KeyPress::char('g'), &c).is_empty());
        assert_eq!(engine.count(), Some(5));
        assert!(engine.pending_timeout().is_some());

        assert!(engine.on_timeout().is_empty());
        assert!(engine.pending_timeout().is_none());
        assert_eq!(engine.count(), None);

        assert!(engine.handle_key(KeyPress::char('5'), &c).is_empty());
        assert!(engine.handle_key(KeyPress::char('g'), &c).is_empty());
        let actions = engine.handle_key(KeyPress::char('g'), &c);
        assert_eq!(actions, vec![Action::BufferStart(Some(5))]);
        assert!(engine.pending_timeout().is_none());
    }

    #[test]
    fn autoindent_cleanup_graphemes_and_ex_xit_regressions() {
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

        let mut g_ed = editor_with("e\u{0301}xy\na\ne\u{0301}zw");
        press_seq(&mut eng, &mut g_ed, "ljj");
        assert_eq!(g_ed.cursor_row_byte_col(), (BufferRow(2), 3));

        let mut bs_comb = editor_with("e\u{0301}a");
        press_seq(&mut eng, &mut bs_comb, "li<BS><Esc>");
        assert_eq!(bs_comb.active_buffer().rope().to_string(), "a");
        assert_eq!(bs_comb.cursor_row_byte_col(), (BufferRow(0), 0));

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

        let actions = engine.handle_key(KeyPress::new(KeyCode::Char('g'), KeyModifiers::SHIFT), &c);
        assert_eq!(actions, vec![Action::BufferEnd(None)]);
        for a in actions {
            engine.execute_action(a, &mut editor).unwrap();
        }
        assert_eq!(editor.cursor_row_byte_col(), (BufferRow(1), 0));

        let actions = engine.handle_key(KeyPress::new(KeyCode::Char(';'), KeyModifiers::SHIFT), &c);
        assert_eq!(actions, vec![Action::EnterCommand]);
        for a in actions {
            engine.execute_action(a, &mut editor).unwrap();
        }
        assert_eq!(engine.mode(), Mode::Command);

        assert_eq!(
            engine.handle_key(KeyPress::new(KeyCode::Char('1'), KeyModifiers::SHIFT), &c),
            vec![Action::CommandInput('!')]
        );
        engine
            .execute_action(Action::CancelCommand, &mut editor)
            .unwrap();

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

        for ctrl_ch in ['\x00', '\x01', '\x08', '\x1b', '\x7f', '\u{0085}'] {
            assert!(
                engine.handle_key(KeyPress::char(ctrl_ch), &c).is_empty(),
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

        assert!(engine.handle_key(KeyPress::char(' '), &c).is_empty());
        assert!(engine.handle_key(KeyPress::char('u'), &c).is_empty());
        assert_eq!(engine.pending_keys().len(), 2);
        let actions = engine.handle_key(KeyPress::char('j'), &c);
        assert_eq!(actions, vec![Action::MoveDown(1)]);
        assert!(engine.pending_keys().is_empty());
        assert!(engine.pending_timeout().is_none());

        assert!(engine.handle_key(KeyPress::char(' '), &c).is_empty());
        assert!(engine.handle_key(KeyPress::char('u'), &c).is_empty());
        assert!(engine.handle_key(KeyPress::char('g'), &c).is_empty());
        assert_eq!(engine.pending_keys().as_slice(), &[KeyPress::char('g')]);
        assert_eq!(
            engine.handle_key(KeyPress::char('g'), &c),
            vec![Action::BufferStart(None)]
        );

        assert!(engine.handle_key(KeyPress::char(' '), &c).is_empty());
        assert!(engine.handle_key(KeyPress::char('u'), &c).is_empty());
        assert!(
            engine
                .handle_key(KeyPress::new(KeyCode::Esc, KeyModifiers::NONE), &c)
                .is_empty()
        );
        assert!(engine.pending_keys().is_empty());

        // Built-in `'g'` prefix + unbound key (`'y'`) aborts both per Vim
        assert!(engine.handle_key(KeyPress::char('g'), &c).is_empty());
        assert!(engine.handle_key(KeyPress::char('y'), &c).is_empty());
        assert!(engine.pending_keys().is_empty());
        assert!(engine.pending_timeout().is_none());
    }

    #[test]
    fn insert_and_command_pending_key_resolution_and_timeout() {
        let mut engine = ModalEngine::new();
        let mut editor = editor_with("hello");
        let c = ctx();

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

        assert!(engine.handle_key(KeyPress::char('j'), &c).is_empty());
        assert!(engine.pending_timeout().is_some());
        assert_eq!(
            engine.handle_key(KeyPress::char('k'), &c),
            vec![Action::ExitInsert]
        );
        assert!(engine.pending_timeout().is_none());

        assert!(engine.handle_key(KeyPress::char('j'), &c).is_empty());
        assert_eq!(
            engine.handle_key(KeyPress::char('z'), &c),
            vec![Action::InsertChar('j'), Action::InsertChar('z')]
        );
        assert!(engine.pending_timeout().is_none());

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
