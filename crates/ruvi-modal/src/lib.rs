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
mod case;
mod closing;
mod cmdline;
mod comments;
mod completion;
mod dispatch;
mod doubled;
mod edit_commands;
mod editing_kit;
mod edits;
pub mod ex;
mod ex_exec;
pub mod ex_run;
mod fed_keys;
pub mod grammar;
mod hint_tables;
pub mod hints;
mod indent;
mod insert;
mod insert_keys;
mod jumps;
mod kept_column;
mod key_conflicts;
pub mod keymap_spec;
mod keys;
mod lists;
mod literal_arg;
pub(crate) mod lua_pattern;
pub mod macros;
mod messages;
mod more_keys;
pub mod motions;
mod nohlsearch;
mod normal_once;
mod numbers;
mod operators;
mod overwrite;
pub use overwrite::OverwriteAnswer;
mod pending_cmd;
mod repeat;
mod replace_mode;
pub mod scopes;
pub mod search;
mod search_cache;
mod set_options;
mod substitute_live;
mod text_operators;
mod user_commands;
mod visual;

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
use ruvi_core::file_lines::line_count;
use ruvi_core::layout::{LayoutError, NavDirection, SplitAxis};
use ruvi_core::placement::{WindowKind, WindowOpen};
use ruvi_core::quickfix::{QuickfixEntry, QuickfixList};
use ruvi_core::registers::{RegisterEntry, RegisterKind, RegisterName};
use ruvi_core::tx::{ChangeSet, Edit, Transaction, TxOrigin, UndoGroupId};

pub use actions::{
    Action, AiSearch, BoolOption, CommandId, Direction, ExCommand, FindCharKind, IncCommandMode,
    InsertPos, ModalError, Mode, MotionKind, NumberOption, OperatorContext, OperatorHook,
    OperatorHookId, OperatorKind, OperatorTarget, SetOptionOp, TextObjectKind, TextObjectSpec,
    VisualKind,
};
pub use case::CaseChange;
pub use completion::{
    CmdlineCompleter, CmdlineCompletionSettings, CompletionContext, CompletionItem,
    CompletionQuery, CompletionResult,
};
pub use edit_commands::EditCommand;
pub use ex::{
    ConfirmChoice, ConfirmPrompt, ConfirmSubStep, ConfirmSubstituteSession, EX_COMMAND_NAMES,
    LineAddr, LineRange, SubstituteFlags, SubstituteOutcome, SubstitutePreview,
    SubstitutePreviewLine, SubstituteSpec, canonical_ex_name, compute_substitute_preview,
    compute_substitute_preview_at, execute_substitute, parse_ex_command, parse_live_substitute,
    parse_set_option, parse_substitute, resolve_line_range, translate_vim_replacement,
};
pub use ex_run::InterruptSource;
pub use hints::{KeyHintKind, KeyHints, is_hint_trigger};
use indent::IndentOptions;
pub use insert_keys::{InsertKey, InsertPrefix};
pub use key_conflicts::KeyTaken;
pub use macros::{MAX_MACRO_DEPTH, MAX_MACRO_STEPS};
use messages::MessageLine;
pub use messages::{MESSAGE_HISTORY_LEN, MessageSeverity, StatusMessage};
pub use scopes::{
    KeyCode, KeyContinuation, KeyModifiers, KeyPress, KeyResolution, KeyScope, KeySequence,
    KeymapEntry, KeymapRegistry, Leaders, ScopeContext,
};
pub use search::{
    MAX_SEARCH_HISTORY, ProjectedSearchHighlights, SearchCacheStats, SearchDirection, SearchEngine,
    SearchError, SearchJump, SearchMatch, SearchOptions, compile_search_regex, find_all_matches,
    find_next, project_matches_to_highlights, strip_case_flags, whole_word_pattern,
    word_under_cursor,
};
pub use user_commands::{UserCommand, UserCommands, find_user_command};

use grammar::{
    BlockInsertSession, GrammarState, LastVisualState, RepeatableEdit, VisualRepeatOp, VisualState,
    apply_count_to_action, count_digit_for, is_builtin_prefix, longest_exact_prefix,
    resolve_literal_arg, resolve_registry_step,
};
use keys::normalize_paste_newlines;
use macros::MacroRecorder;
use motions::{
    AlignCursorRow, LineGraphemes, MotionState, RangeShape, ResolvedRange, char_display_width,
    char_idx_to_row_char_col, clamp_cursor_to_normal_grapheme, current_display_col,
    cursor_row_char_col, execute_motion, is_line_all_vim_blank, leading_indent_string,
    line_content_char_len, linewise_range, resolve_motion_range, resolve_text_object,
    scroll_align_cursor, scroll_full_page, scroll_half_page, scroll_lines, set_cursor_row_char_col,
};

/// Start of the custom command id `:lsprename {name}` produces; the new name
/// follows it.
pub const LSP_RENAME_TO_PREFIX: &str = "lsp.rename_to ";
/// Custom command id `:trust [path]` produces (`"lsp.trust"` or `"lsp.trust <path>"`).
pub const LSP_TRUST_COMMAND: &str = "lsp.trust";
/// Custom command id `:lspinfo` produces.
pub const LSP_INFO_COMMAND: &str = "lsp.info";
/// Custom command id `:lsprestart [server]` produces (`"lsp.restart"` or `"lsp.restart <server>"`).
pub const LSP_RESTART_COMMAND: &str = "lsp.restart";
/// Custom command id `:plugins` produces.
pub const PLUGINS_INFO_COMMAND: &str = "plugins.info";
/// Custom command id `:pluginrestart [name]` produces (`"plugins.restart"` or `"plugins.restart <name>"`).
pub const PLUGIN_RESTART_COMMAND: &str = "plugins.restart";

/// `mini.surround`'s default `n_lines`.
pub const DEFAULT_SURROUND_N_LINES: usize = 20;

/// Default pending-key timeout (`timeoutlen = 300ms`).
pub const DEFAULT_TIMEOUTLEN: Duration = Duration::from_millis(300);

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
    /// Host should show the message history (`:messages`).
    OpenMessages,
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
    status_message: MessageLine,
    search_highlight_active: bool,
    search_engine: SearchEngine,
    last_current_match: Option<SearchMatch>,
    ex_history: Vec<String>,
    history_cursor: Option<usize>,
    history_draft: String,
    inccommand: IncCommandMode,
    /// The rows highlighted with what a `:s` being typed would replace.
    substitute_marked: Option<Vec<std::ops::Range<usize>>>,
    confirm_on_ex: bool,
    overwrite: overwrite::Overwrite,
    autoread: bool,
    ex_run: ex_run::ExRun,
    pending_confirm: Option<ConfirmPrompt>,
    pending_sub_confirm: Option<ConfirmSubstituteSession>,
    insert_undo_group: Option<UndoGroupId>,
    pending_autoindent_row: Option<usize>,
    /// Nesting depth of [`ModalEngine::execute_action`] calls.
    action_depth: u32,
    registry: KeymapRegistry,
    operator_hooks: HashMap<OperatorHookId, Arc<dyn OperatorHook>>,
    /// Ex commands added at run time (plugins).
    user_commands: UserCommands,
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
    typing: insert_keys::Typing,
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
        Self::with_leaders(Leaders::DEFAULT)
    }

    /// Like [`ModalEngine::new`], with `<leader>` and `<localleader>` set to
    /// `leaders` in the default keys.
    #[must_use]
    pub fn with_leaders(leaders: Leaders) -> Self {
        let mut engine = Self::without_default_keys(leaders);
        register_default_bindings(&mut engine.registry);
        engine
    }

    /// Like [`ModalEngine::with_leaders`], with an empty keymap registry: only
    /// the built-in Vim keys work.
    fn without_default_keys(leaders: Leaders) -> Self {
        let registry = KeymapRegistry::with_leaders(leaders);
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
            status_message: MessageLine::default(),
            search_highlight_active: false,
            search_engine: SearchEngine::new(),
            last_current_match: None,
            ex_history: Vec::new(),
            history_cursor: None,
            history_draft: String::new(),
            inccommand: IncCommandMode::Split,
            substitute_marked: None,
            confirm_on_ex: false,
            overwrite: overwrite::Overwrite::default(),
            autoread: true,
            ex_run: ex_run::ExRun::default(),
            pending_confirm: None,
            pending_sub_confirm: None,
            insert_undo_group: None,
            pending_autoindent_row: None,
            action_depth: 0,
            registry,
            operator_hooks: HashMap::new(),
            user_commands: UserCommands::new(),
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
            typing: insert_keys::Typing::default(),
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

    /// Updates [`SearchOptions`] on the internal search engine.
    pub fn set_search_options(&mut self, opts: SearchOptions) {
        self.search_engine.set_options(opts);
        self.search_highlight_active = self.search_engine.highlight_active();
    }

    /// Returns cache hit/miss instrumentation counters for the search engine.
    #[must_use]
    pub const fn search_cache_stats(&self) -> SearchCacheStats {
        self.search_engine.cache_stats()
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
                let max_char = editor.active_buffer().text_end().0;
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
            status_message: self.status_message.current().map(str::to_owned),
            search_highlight_active: self.search_highlight_active,
        }
    }

    /// Turns `mini.ai` textobjects on (`Some(n_lines)`) or off (`None`, Vim objects).
    pub fn set_ai_textobjects(&mut self, n_lines: Option<usize>) {
        self.motion_state.ai_n_lines = n_lines;
        self.grammar.ai_textobjects = n_lines.is_some();
    }
}

fn register_default_bindings(registry: &mut KeymapRegistry) {
    let env = keymap_spec::BindEnv {
        popup: &|_| None,
        is_command: None,
    };
    keymap_spec::register_defaults(registry, keymap_spec::BUILTIN_DEFAULTS, &env);
    keymap_spec::register_groups(registry, keymap_spec::BUILTIN_GROUPS);
}

fn build_scope_ctx(editor: &EditorState) -> ScopeContext {
    let mut ctx = ScopeContext::new(editor.active_buffer_id());
    if let Some(ft) = editor.active_buffer().filetype() {
        ctx = ctx.with_filetype(ft);
    }
    if let Some(layer) = editor.active_key_layer() {
        ctx = ctx.with_layer(layer);
    }
    ctx
}

fn map_layout_error(err: LayoutError) -> ModalError {
    match err {
        LayoutError::CannotCloseLastWindow => ModalError::CannotCloseLastWindow,
        other @ (LayoutError::WindowNotFound(_) | LayoutError::UnsavedChanges(_)) => {
            ModalError::Layout(other)
        }
    }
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
                if er + 1 < line_count(rope) {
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
mod tests;
