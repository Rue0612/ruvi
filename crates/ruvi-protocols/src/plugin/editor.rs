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
        }
    }
}
