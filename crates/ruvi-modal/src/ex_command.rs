//! Parsed Ex (`:`) command representation.

use crate::ex::SubstituteSpec;
use crate::set_options::SetOptionOp;
use ruvi_core::buffer::StateDistance;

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
    /// Go to an open file by its number or a part of its name (`:b`).
    Buffer(Option<String>),
    /// Open the file whose name is under the cursor (`gf`), at the line after
    /// the name when `line` (`gF`).
    OpenNamed {
        /// Whether the line number counts.
        line: bool,
    },
    /// Show the registers, or only the named ones (`:reg [names]`).
    Registers(String),
    /// Go to an older or a newer text (`:earlier`, `:later`).
    TextState {
        /// To an older one.
        back: bool,
        /// How far.
        distance: StateDistance,
    },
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
    /// Open the context menu at the cursor (`:menu`).
    Menu,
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
