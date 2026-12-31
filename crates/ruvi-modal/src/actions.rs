//! Typed modal editing modes, actions, Ex commands, errors, and extensible operator hooks.

use crate::case::CaseChange;
use crate::edit_commands::EditCommand;
use crate::ex::SubstituteSpec;
use crate::insert_keys::InsertKey;
use crate::scopes::KeyPress;
use crate::search::SearchDirection;
use ruvi_core::coords::CharIdx;
use ruvi_core::editor::{BufferId, EditorState};
use ruvi_core::io::IoError;
use ruvi_core::layout::{LayoutError, SplitAxis};
use ruvi_core::registers::RegisterName;
use ruvi_core::tx::TxError;
use thiserror::Error;

/// Errors produced by keymap parsing, command execution, or modal operations.
#[derive(Debug, Error)]
pub enum ModalError {
    /// Failed to parse a key notation string (e.g. unclosed `<...>` or unknown key name).
    #[error("invalid key notation: {0}")]
    InvalidKeyNotation(String),
    /// Unknown Ex command in Command mode.
    #[error("E492: Not an editor command: {0}")]
    UnknownCommand(String),
    /// Invalid or missing arguments for an Ex command.
    #[error("invalid command arguments: {0}")]
    InvalidCommandArgs(String),
    /// Refused to quit because one or more buffers have unsaved modifications.
    #[error("E37: No write since last change (add ! to override)")]
    DirtyBuffer,
    /// Refused to close the final remaining window (`E444`).
    #[error("E444: Cannot close last window")]
    CannotCloseLastWindow,
    /// Layout operation error.
    #[error("{0}")]
    Layout(#[from] LayoutError),
    /// Underlying transaction error while mutating a buffer.
    #[error(transparent)]
    Tx(#[from] TxError),
    /// Underlying file I/O error (e.g. `:w` failure).
    #[error(transparent)]
    Io(#[from] IoError),
    /// Error returned by a custom [`OperatorHook`].
    #[error("operator hook error: {0}")]
    HookError(String),
    /// Invalid register name (`E354`).
    #[error("E354: Invalid register name: '{0}'")]
    InvalidRegister(char),
    /// Macro recursion depth or step limit exceeded.
    #[error("macro execution limit exceeded")]
    MacroLimitExceeded,
    /// Quickfix or location list has no matching entry (`E42` / `E553`).
    #[error("E42: No Errors")]
    NoQuickfixEntry,
    /// Invalid regular expression in search or `:substitute`.
    #[error("invalid regex pattern: {0}")]
    InvalidRegex(String),
    /// Search pattern was not found in the buffer (`E486`).
    #[error("E486: Pattern not found: {0}")]
    PatternNotFound(String),
    /// Backward search hit the top of the buffer with `nowrapscan` (`E384`).
    #[error("E384: search hit TOP without match")]
    HitTop,
    /// Forward search hit the bottom of the buffer with `nowrapscan` (`E385`).
    #[error("E385: search hit BOTTOM without match")]
    HitBottom,
    /// No fold under the cursor (`E490`).
    #[error("E490: No fold found")]
    NoFoldFound,
    /// A program was refused, failed or was stopped.
    #[error("{0}")]
    Program(String),
    /// The user stopped a long command with `<C-c>`.
    #[error("Interrupted")]
    Interrupted,
}

/// Visual selection sub-mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum VisualKind {
    /// Character-wise visual selection (`v`).
    Char,
    /// Line-wise visual selection (`V`).
    Line,
    /// Block-wise visual selection (`<C-v>`).
    Block,
}

/// Active modal editing state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Mode {
    /// Default navigation and command dispatch mode.
    #[default]
    Normal,
    /// Direct text insertion mode.
    Insert,
    /// Ex (`:`) or search command-line mode.
    Command,
    /// Visual selection mode.
    Visual(VisualKind),
    /// Waiting for a motion or text object after an operator (e.g. `d`, `c`, `y`).
    OperatorPending,
    /// Snippet / completion selection mode.
    Select,
}

impl Mode {
    /// Returns the human-readable statusline label for this mode.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Normal => "NORMAL",
            Self::Insert => "INSERT",
            Self::Command => "COMMAND",
            Self::Visual(VisualKind::Char) => "VISUAL",
            Self::Visual(VisualKind::Line) => "V-LINE",
            Self::Visual(VisualKind::Block) => "V-BLOCK",
            Self::OperatorPending => "O-PENDING",
            Self::Select => "SELECT",
        }
    }

    /// Returns `true` if the mode is any [`Mode::Visual`] variant.
    #[must_use]
    pub const fn is_visual(self) -> bool {
        matches!(self, Self::Visual(_))
    }
}

/// Identifier for a host-handled custom command bound in [`crate::scopes::KeymapRegistry`].
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CommandId(pub String);

impl CommandId {
    /// Creates a new [`CommandId`].
    #[must_use]
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    /// Returns the command identifier as a string slice.
    #[must_use]
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

/// Identifier for an extensible [`OperatorHook`].
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct OperatorHookId(pub String);

impl OperatorHookId {
    /// Creates a new [`OperatorHookId`].
    #[must_use]
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    /// Returns the operator hook identifier as a string slice.
    #[must_use]
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

/// Target insertion placement when entering Insert mode from Normal mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum InsertPos {
    /// Insert before the cursor (`i`).
    Before,
    /// Append after the cursor (`a`).
    After,
    /// Insert at the first non-blank character of the current line (`I`).
    LineStart,
    /// Append at the end of the current line (`A`).
    LineEnd,
    /// Open a new line below the current line (`o`).
    NewLineBelow,
    /// Open a new line above the current line (`O`).
    NewLineAbove,
    /// Insert at the start of the line, before its indent (`gI`).
    ColumnZero,
    /// Insert where the last insert ended (`gi`).
    LastInsert,
    /// Replace the characters from the cursor on (`R`).
    Replace,
}

/// Cardinal direction for window focus navigation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Direction {
    /// Focus the split to the left.
    Left,
    /// Focus the split below.
    Down,
    /// Focus the split above.
    Up,
    /// Focus the split to the right.
    Right,
}

/// Single-line character search mode (`f`, `F`, `t`, `T`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FindCharKind {
    /// Search forward onto target character (`f`).
    Forward,
    /// Search backward onto target character (`F`).
    Backward,
    /// Search forward till before target character (`t`).
    TillForward,
    /// Search backward till after target character (`T`).
    TillBackward,
}

/// Built-in or extensible operator kind (`d`, `c`, `y`, `>`, `<`, or hook).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum OperatorKind {
    /// Delete (`d`).
    Delete,
    /// Change (`c`).
    Change,
    /// Yank (`y`).
    Yank,
    /// Shift right (`>`).
    Indent,
    /// Shift left (`<`).
    Dedent,
    /// Change the case (`gu`, `gU`, `g~`, `g?`).
    Case(CaseChange),
    /// Comment lines out or back in (`gc`).
    Comment,
    /// An operator of Vim that Ruvi doesn't have, by its keys: it takes its
    /// motion and only says so.
    Missing(&'static str),
    /// Host/plugin-defined [`OperatorHook`].
    Hook(OperatorHookId),
}

/// Text object family (`w`, `W`, `p`, `s`, delimiters, quotes).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextObjectKind {
    /// Keyword/punctuation word (`iw` / `aw`).
    Word,
    /// Whitespace-delimited WORD (`iW` / `aW`).
    BigWord,
    /// Paragraph (`ip` / `ap`).
    Paragraph,
    /// Sentence (`is` / `as`).
    Sentence,
    /// Parentheses `(...)` (`i(` / `a(` / `i)` / `a)` / `ib` / `ab`).
    Paren,
    /// Square brackets `[...]` (`i[` / `a[` / `i]` / `a]`).
    Bracket,
    /// Curly braces `{...}` (`i{` / `a{` / `i}` / `a}` / `iB` / `aB`).
    Brace,
    /// Angle brackets `<...>` (`i<` / `a<` / `i>` / `a>`).
    Angle,
    /// Double quotes `"..."` (`i"` / `a"`).
    DoubleQuote,
    /// Single quotes `'...'` (`i'` / `a'`).
    SingleQuote,
    /// Backticks `` `...` `` (`` i` `` / `` a` ``).
    Backtick,
    /// `mini.ai` textobject `id`, searched with `search`.
    Ai {
        /// Textobject identifier as typed (`(`, `"`, `a`, `f`, `_`, ...).
        id: char,
        /// How the region is chosen.
        search: AiSearch,
    },
}

/// How an `ai` textobject chooses among candidate regions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AiSearch {
    /// Narrowest region covering the cursor only (`mini.surround`'s `sd`/`sr`).
    Cover,
    /// Narrowest region covering the cursor, else the next one (`a`/`i`).
    CoverOrNext,
    /// Next region after the cursor (`an`/`in`).
    Next,
    /// Previous region before the cursor (`al`/`il`).
    Prev,
}

/// Specification of a text object (`inner` vs `around` and kind).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TextObjectSpec {
    /// `true` for `i{obj}` (inner), `false` for `a{obj}` (around).
    pub inner: bool,
    /// Text object kind.
    pub kind: TextObjectKind,
}

/// Unified motion descriptor for standalone cursor movement and operator targets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MotionKind {
    /// Left (`h`, `<Left>`).
    Left,
    /// Right (`l`, `<Right>`).
    Right,
    /// Down (`j`, `<Down>`).
    Down,
    /// Up (`k`, `<Up>`).
    Up,
    /// Forward character wrapping lines (`<Space>`).
    SpaceForward,
    /// Backward character wrapping lines (`<BS>`).
    BackspaceBackward,
    /// Word forward (`w`).
    WordForward,
    /// Word backward (`b`).
    WordBack,
    /// End of word forward (`e`).
    WordEnd,
    /// End of previous word (`ge`).
    WordEndBack,
    /// WORD forward (`W`).
    BigWordForward,
    /// WORD backward (`B`).
    BigWordBack,
    /// End of WORD forward (`E`).
    BigWordEnd,
    /// End of previous WORD (`gE`).
    BigWordEndBack,
    /// Column 0 (`0`, `<Home>`).
    LineStart,
    /// First non-blank on current line (`^`).
    FirstNonBlank,
    /// End of line (`$`, `<End>`).
    LineEnd,
    /// Last non-blank on current line (`g_`).
    LineLastNonBlank,
    /// 1-based screen display column (`|`).
    ScreenCol,
    /// First non-blank `count` lines down (`+`, `<CR>`).
    FirstNonBlankDown,
    /// First non-blank `count` lines up (`-`).
    FirstNonBlankUp,
    /// First non-blank `count - 1` lines down (`_`).
    FirstNonBlankLine,
    /// Visual display line down (`gj`).
    VisualLineDown,
    /// Visual display line up (`gk`).
    VisualLineUp,
    /// Start of current visual display row (`g0`).
    VisualLineStart,
    /// First non-blank of current visual display row (`g^`).
    VisualFirstNonBlank,
    /// End of current visual display row (`g$`).
    VisualLineEnd,
    /// Buffer start or 1-based line (`gg` / `[count]gg`).
    BufferStart(Option<usize>),
    /// Buffer end or 1-based line (`G` / `[count]G`).
    BufferEnd(Option<usize>),
    /// Paired delimiter match (`%`).
    MatchBracket,
    /// Jump to `count`% of the buffer (`{count}%`).
    PercentFile,
    /// Character search on current line (`f`/`F`/`t`/`T`).
    FindChar {
        /// Search variant.
        kind: FindCharKind,
        /// Target character.
        ch: char,
    },
    /// Repeat last character search (`;` / `,`).
    RepeatFindChar {
        /// `true` for `,` (reverse direction), `false` for `;` (same direction).
        reverse: bool,
    },
    /// Paragraph forward (`}`).
    ParagraphForward,
    /// Paragraph backward (`{`).
    ParagraphBack,
    /// Sentence forward (`)`).
    SentenceForward,
    /// Sentence backward (`(`).
    SentenceBack,
    /// Top line of window (`H`).
    WindowTop,
    /// Middle line of window (`M`).
    WindowMiddle,
    /// Bottom line of window (`L`).
    WindowBottom,
    /// Jump to mark (`'{mark}` or `` `{mark} ``).
    JumpMark {
        /// Mark name (`a..z`, `A..Z`, `0..9`, `'`, `` ` ``, `.`, `[`, `]`, `<`, `>`).
        name: char,
        /// `true` for `'` (linewise to first non-blank), `false` for `` ` `` (exact column).
        linewise: bool,
    },
    /// `mini.ai` `g[` / `g]`: left or right edge of the `a` textobject `id`.
    AiEdge {
        /// `true` for `g]` (right edge), `false` for `g[` (left edge).
        right: bool,
        /// Textobject identifier.
        id: char,
    },
}

/// Target range specification for [`Action::ApplyOperator`].
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum OperatorTarget {
    /// Linewise doubled operator (`dd`, `cc`, `yy`, `>>`, `<<`).
    Linewise,
    /// Motion target with its resolved count (`d2w`, `y$`, etc.).
    Motion {
        /// Motion kind.
        motion: MotionKind,
        /// Motion count (before multiplying by operator count, or combined count).
        count: usize,
    },
    /// Text object target (`diw`, `va"`, etc.).
    TextObject {
        /// Text object spec.
        spec: TextObjectSpec,
        /// Repeat count.
        count: usize,
    },
    /// Active Visual mode selection (`v`/`V`/`<C-v>` + operator).
    VisualSelection,
    /// The comment lines around the cursor (`dgc`).
    CommentLines,
    /// The search match at the cursor or the next one (`dgn`, `dgN`).
    SearchMatch {
        /// `true` for `gn`, `false` for `gN`.
        forward: bool,
    },
}

pub use crate::set_options::{BoolOption, IncCommandMode, NumberOption, SetOptionOp};

/// Parsed Ex (`:`) command representation.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ExCommand {
    /// Empty command line (`:<CR>`), which performs no action.
    NoOp,
    /// Quit cleanly or close active split/tab (`:q` / `:quit`).
    Quit,
    /// Force quit or force close active split/tab (`:q!` / `:quit!`).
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
    /// The user's answer to [`crate::ModalEngine::save_question`]. Only the
    /// dialog sends it; it can't be typed.
    AnswerConfirm(crate::ConfirmChoice),
    /// The user's answer to [`crate::ModalEngine::overwrite_question`]. Only
    /// the dialog sends it; it can't be typed.
    AnswerOverwrite(crate::OverwriteAnswer),
    /// Clear active search highlighting (`:noh` / `:nohlsearch`).
    NoHighlight,
    /// Open or edit a file in the active window (`:e [file]`).
    Edit(Option<String>),
    /// Horizontal split (`:split` / `:sp [file]`).
    Split(Option<String>),
    /// Vertical split (`:vsplit` / `:vs [file]`).
    VSplit(Option<String>),
    /// Close active window (`:close` / `:clo`).
    Close,
    /// Close all other windows in active tab (`:only` / `:on`).
    Only,
    /// Open new tabpage (`:tabnew` / `:tabe [file]`).
    TabNew(Option<String>),
    /// Close active tabpage (`:tabclose` / `:tabc`).
    TabClose,
    /// `:pin`: keep the preview tab.
    Pin,
    /// Switch to next tabpage (`:tabnext` / `:tabn`).
    TabNext,
    /// Switch to previous tabpage (`:tabprev` / `:tabp` / `:tabN`).
    TabPrev,
    /// Next quickfix entry (`:cnext` / `:cn`).
    CNext,
    /// Previous quickfix entry (`:cprev` / `:cp`).
    CPrev,
    /// First quickfix entry (`:cfirst` / `:cfir`).
    CFirst,
    /// Last quickfix entry (`:clast` / `:cla`).
    CLast,
    /// Jump to 1-based quickfix entry (`:cc [n]`).
    CC(Option<usize>),
    /// Open quickfix split (`:copen` / `:cope`).
    COpen,
    /// Close quickfix split (`:cclose` / `:ccl`).
    CClose,
    /// Next location list entry (`:lnext` / `:lne`).
    LNext,
    /// Previous location list entry (`:lprev` / `:lp`).
    LPrev,
    /// First location list entry (`:lfirst` / `:lfir`).
    LFirst,
    /// Last location list entry (`:llast` / `:lla`).
    LLast,
    /// Jump to 1-based location list entry (`:ll [n]`).
    LL(Option<usize>),
    /// Open location list split (`:lopen` / `:lop`).
    LOpen,
    /// Close location list split (`:lclose` / `:lcl`).
    LClose,
    /// Enable diff mode on active window (`:diffthis`).
    DiffThis,
    /// Disable diff mode on active window or active tab (`:diffoff` / `:diffoff!`).
    DiffOff {
        /// `true` for `:diffoff!` (disable across all windows in active tab).
        all: bool,
    },
    /// Open `file` in a vertical split and diff against active window (`:diffsplit` / `:diffs <file>`).
    DiffSplit(String),
    /// Enable diff mode on all windows in the active tab (`:windo diffthis`).
    WindoDiffThis,
    /// Configure `scrollbind` on active window (`Some(true)` set, `Some(false)` unset, `None` toggle).
    SetScrollbind(Option<bool>),
    /// Force-reload active buffer or edit `file` discarding unsaved changes (`:e!` / `:edit!`).
    EditForce(Option<String>),
    /// Quit all windows/tabs if no buffer is dirty (`:qa` / `:qall`).
    QuitAll,
    /// Force quit all windows/tabs discarding unsaved changes (`:qa!` / `:qall!`).
    ForceQuitAll,
    /// Write all dirty buffers and quit all (`:wqa` / `:wqall`).
    WriteQuitAll,
    /// Write every modified buffer that has a file (`:wa` / `:wall`).
    WriteAll,
    /// Rename the symbol under the cursor through the language server
    /// (`:lsprename {name}`).
    LspRename(String),
    /// Trust the active workspace root, or a folder (`:trust [path]`).
    Trust(Option<String>),
    /// Say what doesn't work and how to fix it (`:checkhealth`).
    CheckHealth,
    /// Show running, untrusted, off-limits, and failed language servers (`:lspinfo`).
    LspInfo,
    /// Restart language servers and clear failed-start records (`:lsprestart [server]`).
    LspRestart(Option<String>),
    /// Show external plugin states, crash counts, and last errors (`:plugins`).
    Plugins,
    /// Reset and reactivate an external plugin (`:pluginrestart [name]`).
    PluginRestart(Option<String>),
    /// Switch active window to next open buffer (`:bn` / `:bnext`).
    BufNext,
    /// Switch active window to previous open buffer (`:bp` / `:bprev`).
    BufPrev,
    /// Delete active buffer (`:bd` / `:bd!`).
    BufDelete {
        /// `true` for `:bd!` (discard unsaved changes).
        force: bool,
    },
    /// List open buffers (`:ls` / `:buffers`).
    BufList,
    /// Show the message history (`:messages`); `true` empties it (`:messages clear`).
    Messages(bool),
    /// Search-and-replace command (`:[range]s/.../.../[flags]`).
    Substitute(SubstituteSpec),
    /// Execute an Ex command with interactive confirmation for dirty buffers (`:confirm <cmd>`).
    Confirm(Box<ExCommand>),
    /// Open embedded documentation for optional topic (`:h` / `:help [topic]`).
    Help(Option<String>),
    /// Open the package manager screen (`:packages`).
    Packages,
    /// Configure a window/buffer/search option (`:set ...`).
    SetOption(SetOptionOp),
    /// A command on lines (`:d`, `:m`, `:g`, `:12`).
    Lines(Box<crate::ex::LineCommand>),
    /// Runs a program (`:!`, `:%!sort`, `:r !date`).
    Program(Box<crate::ex::ProgramCommand>),
    /// Change or show the working directory (`:cd [folder]`, `:pwd`).
    WorkingDir(crate::ex::DirCommand),
    /// Commands with `|` between them. The rest is parsed after the first ran.
    Sequence {
        /// The command that runs first.
        first: Box<ExCommand>,
        /// The text after the `|`.
        rest: String,
        /// Whether they may run programs.
        typed: crate::ex::Typed,
    },
}

/// Typed editor actions dispatched by [`crate::ModalEngine`] and [`crate::scopes::KeymapRegistry`].
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Action {
    // --- Motions ---
    /// Move cursor left by `count` characters within the current line (`h`).
    MoveLeft(usize),
    /// Move cursor down by `count` logical lines (`j`).
    MoveDown(usize),
    /// Move cursor up by `count` logical lines (`k`).
    MoveUp(usize),
    /// Move cursor right by `count` characters within the current line (`l`).
    MoveRight(usize),
    /// Move forward `count` words (`w`).
    WordForward(usize),
    /// Move backward `count` words (`b`).
    WordBack(usize),
    /// Move forward to the end of `count` words (`e`).
    WordEnd(usize),
    /// Move to column `0` of the current line (`0`).
    LineStart,
    /// Move to the first non-blank character of the current line (`^`).
    FirstNonBlank,
    /// Move to the end of the current (or `count`-th) line (`$`).
    LineEnd(usize),
    /// Jump to buffer start or 1-based line `n` (`gg` / `[count]gg`).
    BufferStart(Option<usize>),
    /// Jump to buffer end or 1-based line `n` (`G` / `[count]G`).
    BufferEnd(Option<usize>),
    /// Generalized Wave 2A motion with repeat count.
    Motion {
        /// Motion kind.
        kind: MotionKind,
        /// Repeat count (`>= 1`).
        count: usize,
    },
    /// Process these keys after the actions before it ran (a key typed after
    /// a prefix that turned out to be a plain command, like `s` then `x`).
    FeedKeys(Vec<crate::scopes::KeyPress>),
    /// `mini.surround` `sa{motion}{char}` / Visual `sa{char}`: add a surrounding.
    SurroundAdd {
        /// Text to surround (a motion, text object, or the Visual selection).
        target: OperatorTarget,
        /// Surrounding identifier (`(`, `)`, `"`, `q`, `b`, any other char).
        ch: char,
        /// Times to repeat the surrounding (count before `sa`).
        count: usize,
    },
    /// `mini.surround` `sd{char}` (`sdn`/`sdl`: next/previous): delete a surrounding.
    SurroundDelete {
        /// Surrounding identifier.
        ch: char,
        /// `Cover` (around the cursor), `Next`, or `Prev`.
        search: AiSearch,
        /// Which surrounding outwards (`2sd(`).
        count: usize,
    },
    /// `mini.surround` `sr{old}{new}` (`srn`/`srl`): replace a surrounding.
    SurroundReplace {
        /// Surrounding to find.
        input: char,
        /// Surrounding to put instead.
        output: char,
        /// `Cover`, `Next`, or `Prev`.
        search: AiSearch,
        /// Which surrounding outwards.
        count: usize,
    },
    /// Select a text object while in Visual mode.
    SelectTextObject {
        /// Text object specification.
        spec: TextObjectSpec,
        /// Repeat count (`>= 1`).
        count: usize,
    },

    // --- Scrolling & Viewport ---
    /// Scroll half screen down (`<C-d>`).
    ScrollHalfDown(Option<usize>),
    /// Scroll half screen up (`<C-u>`).
    ScrollHalfUp(Option<usize>),
    /// Scroll full page down (`<C-f>`).
    ScrollPageDown(usize),
    /// Scroll full page up (`<C-b>`).
    ScrollPageUp(usize),
    /// Scroll viewport down by `count` lines without moving cursor unless needed (`<C-e>`).
    ScrollLineDown(usize),
    /// Scroll viewport up by `count` lines without moving cursor unless needed (`<C-y>`).
    ScrollLineUp(usize),
    /// Center cursor line in viewport (`zz`).
    ScrollCursorCenter,
    /// Move cursor line to top of viewport (`zt`).
    ScrollCursorTop,
    /// Move cursor line to bottom of viewport (`zb`).
    ScrollCursorBottom,
    /// Close `count` levels of folds around the cursor (`zc`).
    FoldClose(usize),
    /// Open `count` levels of closed folds around the cursor (`zo`).
    FoldOpen(usize),
    /// Toggle the fold under the cursor (`za`).
    FoldToggle(usize),
    /// Open all folds (`zR`).
    FoldOpenAll,
    /// Close all folds (`zM`).
    FoldCloseAll,

    // --- Mode & Editing ---
    /// Transition from Normal mode to Insert mode at the given [`InsertPos`].
    EnterInsert(InsertPos),
    /// Transition from Normal mode to Insert mode at [`InsertPos`] repeating typed text `count` times.
    EnterInsertCount(InsertPos, usize),
    /// Exit Insert mode back to Normal mode (`<Esc>`).
    ExitInsert,
    /// Insert a single character at the cursor in Insert mode.
    InsertChar(char),
    /// Atomically insert pasted text at the cursor in Insert mode.
    InsertPaste(String),
    /// Delete one character (or `smarttab` indent / join line) before the cursor (`<BS>`).
    Backspace,
    /// Split the current line at the cursor with `autoindent` (`<CR>`).
    Newline,
    /// Delete `count` characters under/after the cursor on the current line (`x`).
    DeleteCharUnderCursor(usize),
    /// Delete `count` characters before the cursor on the current line (`X`).
    DeleteCharBeforeCursor(usize),
    /// Replace `count` characters under/after the cursor with `ch` (`r{char}`).
    ReplaceChar {
        /// Replacement character.
        ch: char,
        /// Repeat count.
        count: usize,
    },
    /// Substitute `count` characters (`s`).
    SubstituteChars {
        /// Explicit target register, if any.
        register: Option<RegisterName>,
        /// Repeat count.
        count: usize,
    },
    /// Substitute `count` lines (`S`).
    SubstituteLines {
        /// Explicit target register, if any.
        register: Option<RegisterName>,
        /// Repeat count.
        count: usize,
    },
    /// Paste from `register` (`p` if `after`, `P` otherwise).
    Paste {
        /// Explicit target register, if any.
        register: Option<RegisterName>,
        /// `true` for `p`, `false` for `P`.
        after: bool,
        /// Repeat count.
        count: usize,
    },
    /// Join `count` lines (`J` / `gJ`).
    JoinLines {
        /// Repeat count.
        count: usize,
        /// `true` for `gJ` (no space normalization), `false` for `J`.
        preserve_spaces: bool,
    },
    /// Toggle case of `count` graphemes under the cursor (`~`).
    ToggleCaseChar(usize),
    /// Apply a composable operator (`d`, `c`, `y`, `>`, `<`, or hook) to a target.
    ApplyOperator {
        /// Operator kind.
        op: OperatorKind,
        /// Explicit register prefix, if any.
        register: Option<RegisterName>,
        /// Total effective count (`op_count * motion_count`).
        count: usize,
        /// Target range specification.
        target: OperatorTarget,
    },
    /// Undo `count` entries (`u`).
    Undo(usize),
    /// Redo `count` entries (`<C-r>`).
    Redo(usize),
    /// Repeat the last repeatable change (`.`), optionally overriding count.
    RepeatLastChange(Option<usize>),
    /// Clear active search highlighting (`<Esc>` / `:noh`).
    ClearSearchHighlight,
    /// Enter search command-line mode (`/` or `?`).
    EnterSearch(SearchDirection),
    /// Repeat last search (`n` / `N`).
    RepeatSearch {
        /// `true` for `N` (reverse of last search direction), `false` for `n`.
        reverse: bool,
        /// Repeat count (`>= 1`).
        count: usize,
    },
    /// Search for the keyword under cursor (`*` / `#`).
    SearchWordUnderCursor {
        /// `true` for `*` (forward), `false` for `#` (backward).
        forward: bool,
        /// Repeat count (`>= 1`).
        count: usize,
    },

    // --- Visual Mode ---
    /// Enter or switch Visual mode (`v`, `V`, `<C-v>`).
    EnterVisual(VisualKind),
    /// Exit Visual mode back to Normal mode (`<Esc>` / `<C-c>`).
    ExitVisual,
    /// Swap Visual anchor and cursor (`o` / `O`).
    VisualSwapEnd {
        /// `true` for `O` (horizontal swap only in `VisualKind::Block`).
        horizontal_only_in_block: bool,
    },
    /// Enter multi-row Block Insert (`I`) or Append (`A`) from Visual mode.
    VisualBlockInsert {
        /// `true` for `A` (append), `false` for `I` (insert).
        after: bool,
    },
    /// Re-select the previous Visual selection (`gv`).
    ReselectVisual,

    // --- One-edit commands and Insert mode's control keys ---
    /// `<C-a>`, `gp`, `gn`, `]<Space>`.
    Edit(EditCommand),
    /// `<C-w>`, `<C-r>`, `<C-o>` and the other control keys of Insert mode.
    InsertKey(InsertKey),

    // --- Marks, JumpList, ChangeList, Macros ---
    /// Set local or global mark (`m{mark}`).
    SetMark(char),
    /// Step backward in jump list (`<C-o>`).
    JumpBack(usize),
    /// Step forward in jump list (`<C-i>`).
    JumpForward(usize),
    /// Step older in change list (`g;`).
    ChangeListOlder(usize),
    /// Step newer in change list (`g,`).
    ChangeListNewer(usize),
    /// Start recording macro into register `reg` (`q{reg}`).
    StartMacroRecord(char),
    /// Stop active macro recording (`q`).
    StopMacroRecord,
    /// Replay macro from `reg` (or last replayed register for `@@`) `count` times.
    PlayMacro {
        /// Register character (`a..z`, `0..9`), or `None` for `@@`.
        reg: Option<char>,
        /// Replay count.
        count: usize,
    },

    // --- Splits, Tabs, Quickfix, Diff ---
    /// Split active window (`<C-w>s`, `<C-w>v`).
    SplitWindow {
        /// Split orientation.
        axis: SplitAxis,
        /// Optional file path to open in the new split.
        path: Option<String>,
    },
    /// Close active window (`<C-w>c`, `<C-w>q`).
    CloseWindow,
    /// Close all other windows in active tab (`<C-w>o`).
    OnlyWindow,
    /// Cycle window focus (`<C-w>w`, `<C-w>W`).
    CycleWindow {
        /// `true` for forward (`w`), `false` for backward (`W`).
        forward: bool,
        /// Repeat count.
        count: usize,
    },
    /// Resize active split (`<C-w><`, `>`, `+`, `-`).
    ResizeWindow {
        /// Axis to resize.
        axis: SplitAxis,
        /// Relative permille delta.
        delta_permille: i16,
    },
    /// Equalize split sizes (`<C-w>=`).
    EqualizeWindows,
    /// Focus the previously used window in any tabpage, like Alt+Tab
    /// (`<S-Tab>`); quick repeated presses go further back.
    SwitchRecentWindow,
    /// Keep the preview tab: make it a normal one (`<leader>k`, `:pin`).
    PinTab,
    /// Switch to the tabpage of this number, from 1, or to the next one (`gt`).
    NextTab(Option<usize>),
    /// Switch to previous tabpage (`gT`).
    PrevTab(usize),
    /// Jump `count` diff hunks forward (`]c`) or backward (`[c`).
    JumpDiffHunk {
        /// `true` for `]c`, `false` for `[c`.
        forward: bool,
        /// Repeat count.
        count: usize,
    },
    /// Jump `count` diagnostics forward (`]d`) or backward (`[d`), wrapping.
    JumpDiagnostic {
        /// `true` for `]d`, `false` for `[d`.
        forward: bool,
        /// Repeat count.
        count: usize,
    },
    /// Open the float with the diagnostics of the cursor's line (`<C-w>d`).
    OpenDiagnosticFloat,
    /// Put the buffer's diagnostics in the location list and open it (`<leader>q`).
    DiagnosticsToLoclist,
    /// Select the quickfix/location-list entry under the cursor (`<CR>` in `"qf"`).
    QuickfixSelectCurrent,

    // --- Command / Ex / Lifecycle ---
    /// Enter Ex Command mode (`:`).
    EnterCommand,
    /// Append a character to the Command-mode input buffer.
    CommandInput(char),
    /// Delete the character before the Command-mode cursor (`<BS>`).
    CommandBackspace,
    /// Submit and execute the Command-mode input buffer (`<CR>`).
    SubmitCommand,
    /// Cancel Command mode and return to Normal mode (`<Esc>`).
    CancelCommand,
    /// Step older/newer in command or search history (`<Up>` / `<Down>`).
    CommandHistory {
        /// `true` for older (`<Up>`), `false` for newer (`<Down>`).
        older: bool,
    },
    /// Select the next/previous completion in the Ex popup and put it in the
    /// line (`<Tab>` / `<S-Tab>`, `<C-n>` / `<C-p>`). Without a popup,
    /// `history_fallback` steps through command history instead.
    CommandComplete {
        /// `true` for the next candidate, `false` for the previous one.
        next: bool,
        /// Step command history when no popup is open.
        history_fallback: bool,
    },
    /// Close the completion popup until the next edit (`<C-e>`).
    CommandCompleteDismiss,
    /// Handle a single key press while an interactive `:confirm` or `:s/.../c` prompt is active.
    ConfirmKey(KeyPress),
    /// Quit cleanly if no buffers are dirty (`:q`).
    Quit,
    /// Force quit discarding unsaved changes (`:q!`).
    ForceQuit,
    /// Write the active buffer to its bound path or an explicit path (`:w [path]`).
    Write(Option<String>),
    /// Write the active buffer and quit (`:wq`).
    WriteQuit,
    /// Abort and quit immediately with exit code `1` even when dirty (`:cq`).
    CQuit,
    /// Toggle line wrapping in the active window (`<leader>uw`).
    ToggleWrap,
    /// Focus an adjacent split window (`<C-Left/Down/Up/Right>` / `<C-w>h/j/k/l`).
    FocusWindow(Direction),
    /// Suspend the terminal process (`<C-z>` / `SIGTSTP`).
    Suspend,
    /// Execute a parsed Ex command directly.
    RunEx(ExCommand),
    /// Explicit no-op action.
    NoOp,

    // --- Extensibility ---
    /// Plugin- or host-defined command identifier.
    Custom(CommandId),
    /// Plugin- or host-defined operator hook identifier.
    OperatorHook(OperatorHookId),
}

/// Execution context passed to an [`OperatorHook`].
pub struct OperatorContext<'a> {
    /// Mutable handle to the headless editor state.
    pub editor: &'a mut EditorState,
    /// Target buffer identifier.
    pub buffer_id: BufferId,
    /// Optional inclusive-start, exclusive-end character range `[start, end)` to operate on.
    pub range: Option<(CharIdx, CharIdx)>,
    /// Numeric count prefix supplied by the user (defaults to `1`).
    pub count: usize,
    /// Optional named register prefix (`"a`..`"z`).
    pub register: Option<char>,
}

/// Extensible operator hook interface for plugins such as `mini.surround` (`sa`/`sd`/`sr`)
/// or AI diff operators (`go`/`goo`).
pub trait OperatorHook: Send + Sync {
    /// Returns the unique [`OperatorHookId`] identifying this hook.
    fn id(&self) -> &OperatorHookId;

    /// Executes the operator against the supplied [`OperatorContext`].
    fn execute(&self, ctx: &mut OperatorContext<'_>) -> Result<(), ModalError>;
}
