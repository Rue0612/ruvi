//! Editor state, editing, event and stream types for the external plugin protocol.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::LineRange;
#[cfg(doc)]
use super::{EVENT_NAMES, STALE_VERSION};

/// A buffer, as plugins see it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct BufferRef(pub u64);

/// A 0-based position; `col` counts `char`s.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Position {
    /// Line.
    pub line: usize,
    /// Column in `char`s.
    pub col: usize,
}

/// One open buffer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BufferInfo {
    /// Id for `editor/text` and `editor/edit`.
    pub buffer: BufferRef,
    /// File, if the buffer has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<PathBuf>,
    /// Filetype (`rust`), if known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filetype: Option<String>,
    /// Changes on every edit; pass it to `editor/edit`.
    pub version: u64,
    /// Unsaved changes.
    pub modified: bool,
}

/// `editor/state` result.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EditorStateResult {
    /// Working directory.
    pub cwd: PathBuf,
    /// Mode name (`normal`, `insert`, `visual`, ...).
    pub mode: String,
    /// The buffer in the active window.
    pub active: BufferRef,
    /// Cursor in the active window.
    pub cursor: Position,
    /// Visual selection in the active window, when there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selection: Option<(Position, Position)>,
    /// Every open buffer.
    pub buffers: Vec<BufferInfo>,
}

/// `editor/text` parameters.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditorTextParams {
    /// Buffer.
    pub buffer: BufferRef,
    /// Only these lines (inclusive); the whole buffer when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lines: Option<LineRange>,
}

/// `editor/text` result.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditorTextResult {
    /// The text, with `\n` line ends.
    pub text: String,
    /// Buffer version the text belongs to.
    pub version: u64,
}

/// One replacement in `editor/edit`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextEdit {
    /// Start (inclusive).
    pub start: Position,
    /// End (exclusive).
    pub end: Position,
    /// Replacement text.
    pub text: String,
}

/// `editor/edit` parameters. All edits refer to the buffer as it is at
/// `version`, must not overlap, and are applied as one undoable change. If
/// the buffer changed since `version`, nothing is applied and the call fails
/// with [`STALE_VERSION`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditorEditParams {
    /// Buffer.
    pub buffer: BufferRef,
    /// Version the edits were computed against.
    pub version: u64,
    /// Replacements.
    pub edits: Vec<TextEdit>,
}

/// `editor/edit` result.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditorEditResult {
    /// The buffer's version after the change.
    pub version: u64,
}

/// `editor/subscribe` parameters: the full set of events to receive from now on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubscribeParams {
    /// Event names ([`EVENT_NAMES`]).
    pub events: Vec<String>,
}

/// `editor/event` notification.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EditorEventParams {
    /// Event name ([`EVENT_NAMES`]).
    pub event: String,
    /// Buffer the event is about, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub buffer: Option<BufferRef>,
    /// File the event is about (the new path for `FileDidRename`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<PathBuf>,
    /// Old path for `FileDidRename`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old_path: Option<PathBuf>,
    /// The buffer's new version, for `TextChanged`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<u64>,
    /// The cursor in the active window, for `CursorMoved`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<Position>,
    /// The new mode name, for `ModeChanged` (as in `editor/state`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    /// The active selection, for `SelectionChanged` (`None` when cleared).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selection: Option<PluginSelection>,
}

/// Visual selection payload for `SelectionChanged`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginSelection {
    /// Mode name (`visual`, `visual-line`, `visual-block`).
    pub mode: String,
    /// Selection start (inclusive, ordered before `end`).
    pub start: Position,
    /// Selection end (inclusive).
    pub end: Position,
}

/// Where `editor/open` opens a file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum OpenTarget {
    /// Reuse the active window.
    #[default]
    Current,
    /// Open in a new tab.
    Tab,
    /// Open in a split of the current tab, or like `Tab` when the user keeps
    /// the screen undivided.
    Split,
}

const fn default_true() -> bool {
    true
}

/// `editor/open` parameters (Plugin → Ruvi).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EditorOpenParams {
    /// File path (relative to project root or absolute).
    pub path: String,
    /// Optional 0-based line to jump to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
    /// Optional 0-based char column to jump to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub col: Option<usize>,
    /// Window placement (`current`, `tab`, or `split`).
    #[serde(default)]
    pub target: OpenTarget,
    /// Whether to focus the opened window/tab (defaults to `true`).
    #[serde(default = "default_true")]
    pub focus: bool,
}

/// `editor/open` result.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditorOpenResult {
    /// Opened (or already-open) buffer id.
    pub buffer: BufferRef,
}

/// `editor/diagnostics` parameters (Plugin → Ruvi).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditorDiagnosticsParams {
    /// Restrict results to this buffer; when omitted, return diagnostics for
    /// all open buffers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub buffer: Option<BufferRef>,
}

/// Severity of a [`PluginDiagnostic`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DiagnosticSeverity {
    /// Error.
    Error,
    /// Warning.
    Warning,
    /// Information.
    Info,
    /// Hint.
    Hint,
}

/// One diagnostic entry returned by `editor/diagnostics`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginDiagnostic {
    /// Buffer id.
    pub buffer: BufferRef,
    /// File path of the buffer, if it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<PathBuf>,
    /// 0-based start line.
    pub line: usize,
    /// 0-based start char column.
    pub col: usize,
    /// 0-based end line.
    pub end_line: usize,
    /// 0-based end char column.
    pub end_col: usize,
    /// Severity.
    pub severity: DiagnosticSeverity,
    /// Reporting tool (`rustc`, `clippy`, ...), if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// Diagnostic code (`E0308`), if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    /// Diagnostic message.
    pub message: String,
}

/// `editor/diagnostics` result.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditorDiagnosticsResult {
    /// Matching diagnostics.
    pub diagnostics: Vec<PluginDiagnostic>,
}

/// `editor/diagnostics/set` parameters (Plugin → Ruvi): everything the plugin
/// marks in one buffer, in place of what it marked there before.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditorDiagnosticsSetParams {
    /// Buffer.
    pub buffer: BufferRef,
    /// Version the positions are for; the buffer's current one when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<u64>,
    /// The new list; empty clears it.
    pub diagnostics: Vec<SetDiagnostic>,
}

/// One entry of `editor/diagnostics/set`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetDiagnostic {
    /// 0-based start line.
    pub line: usize,
    /// 0-based start char column; the line's first non-blank when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub col: Option<usize>,
    /// 0-based end line; `line` when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_line: Option<usize>,
    /// 0-based end char column; the end of the line when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_col: Option<usize>,
    /// Severity.
    pub severity: DiagnosticSeverity,
    /// Diagnostic code, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    /// What is wrong.
    pub message: String,
}

/// A tabpage, as plugins see it (`tab/open`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct TabRef(pub u64);

/// `tab/focus` parameters (Plugin → Ruvi).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TabFocusParams {
    /// A tab the plugin opened.
    pub tab: TabRef,
    /// The block of the tab's chat to select.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block: Option<u64>,
}

/// `tab/open` parameters (Plugin → Ruvi).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TabOpenParams {
    /// Directory that becomes this tab's file-tree, picker and LSP root.
    pub root: String,
    /// Optional custom tab label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Whether to focus the new tab (defaults to `true`).
    #[serde(default = "default_true")]
    pub focus: bool,
    /// Show a transcript buffer the plugin owns (decision 0022): no file,
    /// read-only to the user, never saved, unlisted. With only `ui`, the
    /// plugin may stream into it with `editor/stream/*`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub transcript: bool,
    /// Show a chat the plugin fills with `chat/*` (decision 0032), in place
    /// of a transcript.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub chat: bool,
    /// Show a home the plugin fills with `home/update` (decision 0041). A
    /// plugin has one: asking again goes to it and answers with its tab.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub home: bool,
    /// The home answers `home/show`: it takes the place of the empty tab
    /// Ruvi started with, and is refused once the user started working.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub at_start: bool,
}

/// `tab/open` result.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TabOpenResult {
    /// New tab id.
    pub tab: TabRef,
    /// The transcript buffer, when `transcript` was asked for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub buffer: Option<BufferRef>,
}

/// A text stream, as plugins see it (`editor/stream/*`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct StreamRef(pub u64);

/// `editor/stream/open` parameters.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StreamOpenParams {
    /// Buffer to write into.
    pub buffer: BufferRef,
    /// Where the text goes, in the buffer as it is now.
    pub at: Position,
}

/// `editor/stream/open` result.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StreamOpenResult {
    /// The new stream.
    pub stream: StreamRef,
}

/// `editor/stream/write` parameters.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StreamWriteParams {
    /// Stream.
    pub stream: StreamRef,
    /// Text to add after what the stream wrote so far.
    pub text: String,
}

/// `editor/stream/close` parameters.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StreamCloseParams {
    /// Stream.
    pub stream: StreamRef,
    /// Remove everything the stream wrote instead of keeping it.
    #[serde(default)]
    pub cancel: bool,
}

impl EditorEventParams {
    /// An event with only its name set.
    #[must_use]
    pub fn named(event: &str) -> Self {
        Self {
            event: event.to_owned(),
            buffer: None,
            path: None,
            old_path: None,
            version: None,
            cursor: None,
            mode: None,
            selection: None,
        }
    }
}
