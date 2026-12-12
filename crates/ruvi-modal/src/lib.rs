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
mod cmdline;
mod completion;
mod editing_kit;
mod edits;
pub mod ex;
mod ex_exec;
pub mod grammar;
pub mod hints;
mod insert;
pub(crate) mod lua_pattern;
pub mod macros;
pub mod motions;
mod operators;
mod repeat;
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
pub use completion::{
    CmdlineCompleter, CmdlineCompletionSettings, CompletionItem, CompletionResult,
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

/// Start of the custom command id `:LspRename {name}` produces; the new name
/// follows it.
pub const LSP_RENAME_TO_PREFIX: &str = "lsp.rename_to ";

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
    /// Nesting depth of [`ModalEngine::execute_action`] calls.
    action_depth: u32,
    registry: KeymapRegistry,
    operator_hooks: HashMap<OperatorHookId, Arc<dyn OperatorHook>>,
    /// Ex commands added at run time (plugins): name -> command id.
    user_commands: HashMap<String, CommandId>,
    /// What was typed after the user command that produced the last
    /// [`DispatchOutcome::Custom`].
    custom_args: Option<String>,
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
    completer: Option<Arc<dyn CmdlineCompleter>>,
    completion_settings: CmdlineCompletionSettings,
    completion: Option<completion::CompletionState>,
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
            action_depth: 0,
            registry,
            operator_hooks: HashMap::new(),
            user_commands: HashMap::new(),
            custom_args: None,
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
            completer: None,
            completion_settings: CmdlineCompletionSettings::default(),
            completion: None,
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

    /// Adds the Ex command `:name`, which dispatches
    /// [`DispatchOutcome::Custom`]`(id)`; what follows the name is available
    /// from [`ModalEngine::take_custom_args`].
    ///
    /// Returns `false` and changes nothing when `name` is a built-in
    /// command or already taken, so a plugin can never shadow `:write`.
    pub fn register_user_command(&mut self, name: &str, id: CommandId) -> bool {
        let builtin = !matches!(parse_ex_command(name), Err(ModalError::UnknownCommand(_)));
        if builtin || self.user_commands.contains_key(name) {
            return false;
        }
        self.user_commands.insert(name.to_owned(), id);
        true
    }

    /// The text typed after a user command, for the
    /// [`DispatchOutcome::Custom`] it just produced (empty if none).
    pub fn take_custom_args(&mut self) -> String {
        self.custom_args.take().unwrap_or_default()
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
                completion: self.completion_snapshot(),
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

        // A command that starts in Normal mode spans every action until the
        // engine is back in Normal mode (e.g. "A…<Esc>", "v…d", ":s…<CR>").
        // Nested calls (dot-repeat, macros) belong to the outer command.
        let outermost = self.action_depth == 0;
        if outermost && self.mode == Mode::Normal {
            editor.set_undo_origin();
        }
        self.action_depth += 1;
        let res = self.dispatch_action(action, editor);
        self.action_depth -= 1;
        if outermost && self.mode == Mode::Normal {
            editor.clear_undo_origin();
        }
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
            Action::JumpDiagnostic { forward, count } => {
                self.status_message = Some(
                    editor
                        .jump_diagnostic(forward, count.max(1))
                        .unwrap_or_else(|| "No diagnostics found".to_owned()),
                );
                Ok(DispatchOutcome::Continue)
            }
            Action::OpenDiagnosticFloat => {
                if !editor.open_diagnostic_float(true) {
                    self.status_message = Some("No diagnostics found".to_owned());
                }
                Ok(DispatchOutcome::Continue)
            }
            Action::DiagnosticsToLoclist => {
                if editor.diagnostics_to_loclist() == 0 {
                    self.status_message = Some("No diagnostics found".to_owned());
                }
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
                self.refresh_completion(editor);
                Ok(DispatchOutcome::Continue)
            }
            Action::CommandComplete {
                next,
                history_fallback,
            } => {
                if self.mode == Mode::Command
                    && !self.cycle_completion(next, editor)
                    && history_fallback
                {
                    self.step_cmdline_history(!next, editor);
                }
                Ok(DispatchOutcome::Continue)
            }
            Action::CommandCompleteDismiss => {
                self.dismiss_completion();
                Ok(DispatchOutcome::Continue)
            }
            Action::CommandInput(ch) => {
                if self.mode == Mode::Command && !ch.is_control() {
                    let pos = self.cmdline_cursor.min(self.cmdline.len());
                    self.cmdline.insert(pos, ch);
                    self.cmdline_cursor = pos + ch.len_utf8();
                    self.history_cursor = None;
                    self.refresh_completion(editor);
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
                            self.refresh_completion(editor);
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
}

fn register_default_bindings(registry: &mut KeymapRegistry) {
    let normal = KeyScope::Global(Mode::Normal);
    let defaults = [
        (
            "<Esc>",
            Action::ClearSearchHighlight,
            "Clear search highlight",
        ),
        (
            "<leader>q",
            Action::DiagnosticsToLoclist,
            "Open diagnostic [Q]uickfix list",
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
        KeyCode::Tab if !key.modifiers.ctrl && !key.modifiers.alt => {
            Some(Action::CommandComplete {
                next: true,
                history_fallback: false,
            })
        }
        KeyCode::BackTab if !key.modifiers.ctrl && !key.modifiers.alt => {
            Some(Action::CommandComplete {
                next: false,
                history_fallback: false,
            })
        }
        KeyCode::Char('n') if key.modifiers == KeyModifiers::CTRL => {
            Some(Action::CommandComplete {
                next: true,
                history_fallback: true,
            })
        }
        KeyCode::Char('p') if key.modifiers == KeyModifiers::CTRL => {
            Some(Action::CommandComplete {
                next: false,
                history_fallback: true,
            })
        }
        KeyCode::Char('e') if key.modifiers == KeyModifiers::CTRL => {
            Some(Action::CommandCompleteDismiss)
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
    fn user_commands_dispatch_custom_with_their_arguments() {
        let mut editor = EditorState::new();
        let mut engine = ModalEngine::new();
        let id = CommandId::new("plugin.store.Store");
        assert!(engine.register_user_command("Store", id.clone()));
        assert!(
            !engine.register_user_command("Store", CommandId::new("other")),
            "a taken name stays with its first owner"
        );
        assert!(
            !engine.register_user_command("Packages", CommandId::new("other")),
            "a built-in command cannot be shadowed"
        );

        press_seq(&mut engine, &mut editor, ":Store  install foo ");
        let out = engine
            .execute_action(Action::SubmitCommand, &mut editor)
            .unwrap();
        assert_eq!(out, DispatchOutcome::Custom(id));
        assert_eq!(engine.take_custom_args(), "install foo");
        assert_eq!(engine.take_custom_args(), "", "taken once");

        press_seq(&mut engine, &mut editor, ":Store");
        engine
            .execute_action(Action::SubmitCommand, &mut editor)
            .unwrap();
        assert_eq!(engine.take_custom_args(), "");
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

    struct FakeCompleter;
    impl CmdlineCompleter for FakeCompleter {
        fn complete(
            &self,
            line: &str,
            _editor: &EditorState,
            _max: usize,
        ) -> Option<CompletionResult> {
            let (start, word) = line
                .rsplit_once(' ')
                .map_or((0, line), |(a, w)| (a.len() + 1, w));
            let items: Vec<CompletionItem> = ["write", "wq", "wall"]
                .iter()
                .filter(|n| n.starts_with(word))
                .map(|n| CompletionItem {
                    text: (*n).to_owned(),
                    label: String::new(),
                    detail: "d".to_owned(),
                })
                .collect();
            Some(CompletionResult { start, items })
        }
    }

    #[test]
    fn cmdline_completion_cycles_and_keeps_the_candidates() {
        let mut engine = ModalEngine::new();
        let mut editor = editor_with("x");
        engine.set_cmdline_completion(
            Some(Arc::new(FakeCompleter)),
            CmdlineCompletionSettings {
                visible_rows: 2,
                ..CmdlineCompletionSettings::default()
            },
        );
        press_seq(&mut engine, &mut editor, ":w");
        let snap = engine.cmdline_snapshot().unwrap().completion.unwrap();
        assert_eq!((snap.items.len(), snap.total, snap.selected), (2, 3, None));
        press_seq(&mut engine, &mut editor, "<Tab>");
        assert_eq!(engine.cmdline_snapshot().unwrap().text, "write");
        press_seq(&mut engine, &mut editor, "<Tab><Tab>");
        let snap = engine.cmdline_snapshot().unwrap();
        assert_eq!(snap.text, "wall");
        // Scrolled so the selection stays visible.
        assert_eq!(snap.completion.unwrap().selected, Some(1));
        // Past the last item the typed text returns, S-Tab goes back.
        press_seq(&mut engine, &mut editor, "<Tab>");
        assert_eq!(engine.cmdline_snapshot().unwrap().text, "w");
        press_seq(&mut engine, &mut editor, "<S-Tab>");
        assert_eq!(engine.cmdline_snapshot().unwrap().text, "wall");
        // Typing refilters from what is now on the line.
        press_seq(&mut engine, &mut editor, "<BS>");
        assert_eq!(engine.cmdline_snapshot().unwrap().text, "wal");
        // <C-e> closes the popup; Tab then does nothing.
        press_seq(&mut engine, &mut editor, "<C-e>");
        assert!(engine.cmdline_snapshot().unwrap().completion.is_none());
        press_seq(&mut engine, &mut editor, "<Tab>");
        assert_eq!(engine.cmdline_snapshot().unwrap().text, "wal");
    }

    #[test]
    fn cmdline_completion_off_means_no_popup_and_ctrl_n_steps_history() {
        let mut engine = ModalEngine::new();
        let mut editor = editor_with("x");
        engine.set_cmdline_completion(
            Some(Arc::new(FakeCompleter)),
            CmdlineCompletionSettings {
                enabled: false,
                ..CmdlineCompletionSettings::default()
            },
        );
        press_seq(&mut engine, &mut editor, ":noh<CR>:w");
        assert!(engine.cmdline_snapshot().unwrap().completion.is_none());
        press_seq(&mut engine, &mut editor, "<Tab>");
        assert_eq!(engine.cmdline_snapshot().unwrap().text, "w");
        press_seq(&mut engine, &mut editor, "<C-p>");
        assert_eq!(engine.cmdline_snapshot().unwrap().text, "noh");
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
