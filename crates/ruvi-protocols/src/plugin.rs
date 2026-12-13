//! The external plugin protocol, version [`PROTOCOL_VERSION`] (T7.1).
//!
//! A plugin is a separate program, written in any language. Ruvi starts it
//! with its stdin and stdout connected to Ruvi and speaks **JSON-RPC 2.0**
//! over the same `Content-Length` framing as LSP ([`crate::codec`],
//! [`crate::jsonrpc`]). The plugin's stderr goes to Ruvi's log.
//!
//! This module defines the method names and their typed parameters and
//! results. The full description, with examples, is `:help plugin-api`
//! (`crates/ruvi/docs/plugin-api.md`); keep both in step.
//!
//! # Life cycle
//!
//! 1. Ruvi → plugin `initialize` ([`InitializeParams`] → [`InitializeResult`]).
//! 2. Ruvi → plugin `initialized` (notification). The plugin may now call Ruvi.
//! 3. Calls in both directions.
//! 4. Ruvi → plugin `shutdown` (request), then `exit` (notification).
//!
//! # Permissions
//!
//! Every plugin → Ruvi method needs one [`Capability`] ([`plugin_method_access`]).
//! Ruvi answers a call the plugin was not granted with
//! [`PERMISSION_DENIED`] and an unknown method with
//! [`crate::jsonrpc::error_codes::METHOD_NOT_FOUND`].
//!
//! # Positions
//!
//! Lines and columns are 0-based. A column counts Unicode scalar values
//! (`char`s), not bytes or UTF-16 units, so every language can index a line
//! without extra work.

use std::path::PathBuf;

pub use ruvi_core::plugin_api::{Capability, EVENT_NAMES, PROTOCOL_VERSION};
use serde::{Deserialize, Serialize};

/// JSON-RPC error code for a call the plugin has no permission for. Inside
/// the range JSON-RPC reserves for implementation-defined server errors.
pub const PERMISSION_DENIED: i64 = -32010;

/// JSON-RPC error code for an edit whose `version` is no longer the buffer's.
pub const STALE_VERSION: i64 = -32011;

/// Default largest message (frame body) Ruvi accepts from a plugin.
pub const DEFAULT_MAX_MESSAGE_LEN: usize = 8 * 1024 * 1024;

/// Method names.
pub mod methods {
    /// Ruvi → plugin request: start the session.
    pub const INITIALIZE: &str = "initialize";
    /// Ruvi → plugin notification: the plugin may call Ruvi now.
    pub const INITIALIZED: &str = "initialized";
    /// Ruvi → plugin request: finish pending work, then wait for `exit`.
    pub const SHUTDOWN: &str = "shutdown";
    /// Ruvi → plugin notification: exit now.
    pub const EXIT: &str = "exit";
    /// Ruvi → plugin request: the user ran one of the plugin's commands.
    pub const COMMAND_RUN: &str = "command/run";
    /// Ruvi → plugin notification: an editor event the plugin subscribed to.
    pub const EDITOR_EVENT: &str = "editor/event";
    /// Ruvi → plugin notification: a key bound by a plugin view was pressed.
    pub const UI_KEY: &str = "ui/key";
    /// Ruvi → plugin notification: the user closed a plugin view.
    pub const UI_CLOSED: &str = "ui/closed";

    /// Plugin → Ruvi request: open a float or panel.
    pub const UI_OPEN: &str = "ui/open";
    /// Plugin → Ruvi request: replace the content of an open view.
    pub const UI_UPDATE: &str = "ui/update";
    /// Plugin → Ruvi request: close a view.
    pub const UI_CLOSE: &str = "ui/close";
    /// Plugin → Ruvi request: show a message on the command line.
    pub const UI_NOTIFY: &str = "ui/notify";
    /// Plugin → Ruvi request: add an Ex command at run time.
    pub const COMMAND_REGISTER: &str = "command/register";
    /// Plugin → Ruvi request: the active buffer, cursor, mode and open buffers.
    pub const EDITOR_STATE: &str = "editor/state";
    /// Plugin → Ruvi request: text of a buffer (or some of its lines).
    pub const EDITOR_TEXT: &str = "editor/text";
    /// Plugin → Ruvi request: change a buffer, as one undoable step.
    pub const EDITOR_EDIT: &str = "editor/edit";
    /// Plugin → Ruvi request: choose which editor events to receive.
    pub const EDITOR_SUBSCRIBE: &str = "editor/subscribe";
    /// Plugin → Ruvi request: start writing text in real time at a position.
    pub const EDITOR_STREAM_OPEN: &str = "editor/stream/open";
    /// Plugin → Ruvi request: write more text at the end of a stream.
    pub const EDITOR_STREAM_WRITE: &str = "editor/stream/write";
    /// Plugin → Ruvi request: end a stream, keeping or removing its text.
    pub const EDITOR_STREAM_CLOSE: &str = "editor/stream/close";
    /// Plugin → Ruvi request: grammars, servers and plugins with their status.
    pub const PACKAGES_LIST: &str = "packages/list";
    /// Plugin → Ruvi request: install, update, remove or roll back packages.
    pub const PACKAGES_RUN: &str = "packages/run";
    /// Plugin → Ruvi notification: write a line to Ruvi's log.
    pub const LOG: &str = "log";
}

/// What a plugin → Ruvi method needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// Every plugin may call it.
    Open,
    /// Only a plugin granted this capability.
    Needs(Capability),
}

/// The permission a plugin → Ruvi method needs; `None` for an unknown method.
///
/// This table is the single place that maps methods to permissions; the host
/// checks it before it looks at the parameters.
#[must_use]
pub fn plugin_method_access(method: &str) -> Option<Access> {
    use methods as m;
    let access = match method {
        m::LOG => Access::Open,
        m::UI_OPEN | m::UI_UPDATE | m::UI_CLOSE | m::UI_NOTIFY | m::COMMAND_REGISTER => {
            Access::Needs(Capability::Ui)
        }
        m::EDITOR_STATE | m::EDITOR_TEXT | m::EDITOR_SUBSCRIBE => {
            Access::Needs(Capability::EditorRead)
        }
        m::EDITOR_EDIT
        | m::EDITOR_STREAM_OPEN
        | m::EDITOR_STREAM_WRITE
        | m::EDITOR_STREAM_CLOSE => Access::Needs(Capability::EditorWrite),
        m::PACKAGES_LIST => Access::Needs(Capability::PackagesRead),
        m::PACKAGES_RUN => Access::Needs(Capability::PackagesWrite),
        _ => return None,
    };
    Some(access)
}

/// Every plugin → Ruvi method, for docs and tests.
pub const PLUGIN_METHODS: &[&str] = &[
    methods::UI_OPEN,
    methods::UI_UPDATE,
    methods::UI_CLOSE,
    methods::UI_NOTIFY,
    methods::COMMAND_REGISTER,
    methods::EDITOR_STATE,
    methods::EDITOR_TEXT,
    methods::EDITOR_EDIT,
    methods::EDITOR_SUBSCRIBE,
    methods::EDITOR_STREAM_OPEN,
    methods::EDITOR_STREAM_WRITE,
    methods::EDITOR_STREAM_CLOSE,
    methods::PACKAGES_LIST,
    methods::PACKAGES_RUN,
    methods::LOG,
];

// ---------------------------------------------------------------------------
// Life cycle

/// `initialize` parameters.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InitializeParams {
    /// [`PROTOCOL_VERSION`].
    pub protocol_version: u32,
    /// Ruvi's version (`0.1.0`).
    pub ruvi_version: String,
    /// The plugin's name from `config.toml`.
    pub name: String,
    /// What the plugin may do. Calls needing anything else fail.
    pub granted: Vec<Capability>,
    /// A directory the plugin owns for its own state (created by Ruvi).
    pub data_dir: PathBuf,
    /// Project root, when Ruvi found one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root: Option<PathBuf>,
}

/// `initialize` result.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InitializeResult {
    /// Must equal [`PROTOCOL_VERSION`]; Ruvi stops the plugin otherwise.
    pub protocol_version: u32,
    /// Editor events to receive from the start ([`EVENT_NAMES`]). Needs
    /// `editor-read`, like `editor/subscribe`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub subscribe: Vec<String>,
}

// ---------------------------------------------------------------------------
// Commands

/// `command/run` parameters (Ruvi → plugin). The result is `null`; an error
/// response is shown to the user.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandRunParams {
    /// Command name without the `:` (`Store`).
    pub name: String,
    /// Everything typed after the command name, trimmed.
    #[serde(default)]
    pub args: String,
    /// `:'<,'>Cmd` line range, 0-based and inclusive, when one was given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub range: Option<LineRange>,
}

/// `command/register` parameters: add an Ex command at run time.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandRegisterParams {
    /// Same rules as manifest commands: `Store`, `OpencodeAsk`.
    pub name: String,
    /// Shown in completion and the command picker.
    #[serde(default)]
    pub desc: String,
}

/// 0-based inclusive line range.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LineRange {
    /// First line.
    pub start: usize,
    /// Last line (inclusive).
    pub end: usize,
}

// ---------------------------------------------------------------------------
// UI

/// How a view is placed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ViewKind {
    /// Centered floating window with a rounded border.
    #[default]
    Float,
    /// Panel along the right edge, beside the editor.
    PanelRight,
    /// Panel along the bottom edge.
    PanelBottom,
}

/// Named styles a span can use. Ruvi maps each one to a key of the active
/// theme, so a plugin never picks a color.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Style {
    /// Normal text.
    #[default]
    Normal,
    /// Headings and titles.
    Title,
    /// Secondary, dimmed text.
    Muted,
    /// Highlighted text (names, links).
    Accent,
    /// Key names in a legend (`i install`).
    Key,
    /// Something went well (installed).
    Ok,
    /// Needs attention (update available).
    Warn,
    /// Failed.
    Error,
    /// Neutral information.
    Info,
}

/// A run of text with one style.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Span {
    /// Text; control characters are shown escaped, never interpreted.
    pub text: String,
    /// Style.
    #[serde(default)]
    pub style: Style,
}

/// A key a view reacts to. Pressing it sends `ui/key` with `action`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ViewKey {
    /// Key in Vim notation (`i`, `<CR>`, `<C-r>`).
    pub key: String,
    /// Plugin-chosen name sent back in `ui/key`.
    pub action: String,
    /// Shown in the view's key legend and which-key.
    #[serde(default)]
    pub desc: String,
}

/// Everything Ruvi needs to draw a view. Ruvi owns scrolling, the cursor
/// line, `q`/`<Esc>` to close, and the colors.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    /// Placement.
    #[serde(default)]
    pub kind: ViewKind,
    /// Title in the border.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Width as a percentage of the screen (1-100). Omitted: Ruvi's
    /// configured default for this kind of view.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u8>,
    /// Height as a percentage of the screen (1-100).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u8>,
    /// Content, one entry per line.
    #[serde(default)]
    pub lines: Vec<Vec<Span>>,
    /// Show a movable cursor line, so the view works as a list. `ui/key`
    /// then carries the selected line.
    #[serde(default)]
    pub list: bool,
    /// Keys the view reacts to.
    #[serde(default)]
    pub keys: Vec<ViewKey>,
}

/// `ui/open` result and the `window` of other `ui/*` calls.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ViewId(pub u64);

/// `ui/open` result.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiOpenResult {
    /// The new view.
    pub view: ViewId,
}

/// `ui/update` parameters.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiUpdateParams {
    /// View to replace.
    pub view: ViewId,
    /// New content. The cursor line stays where it was when it still exists.
    #[serde(flatten)]
    pub content: View,
}

/// `ui/close` parameters and `ui/closed` notification.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ViewRef {
    /// The view.
    pub view: ViewId,
}

/// `ui/key` notification.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiKeyParams {
    /// The view.
    pub view: ViewId,
    /// The `action` of the [`ViewKey`].
    pub action: String,
    /// Selected line (0-based) of a `list` view.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
}

/// Severity of `ui/notify` and `log`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Level {
    /// Debug detail (log only).
    Debug,
    /// Normal message.
    #[default]
    Info,
    /// Warning.
    Warn,
    /// Error.
    Error,
}

/// `ui/notify` and `log` parameters.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageParams {
    /// Text.
    pub message: String,
    /// Severity.
    #[serde(default)]
    pub level: Level,
}

// ---------------------------------------------------------------------------
// Editor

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

// ---------------------------------------------------------------------------
// Packages

/// Package kinds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PackageKind {
    /// Tree-sitter grammar.
    Grammar,
    /// Language server.
    Server,
    /// External plugin.
    Plugin,
}

/// One row of `packages/list`, like a row of `:Packages`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackageInfo {
    /// Kind.
    pub kind: PackageKind,
    /// Name.
    pub name: String,
    /// Status as `:Packages` words it (`installed`, `update available`,
    /// `not installed`, `found in PATH`, `no build for this platform`,
    /// `not in config`, `not in catalog`).
    pub status: String,
    /// Installed version or commit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub installed: Option<String>,
    /// Version the catalog or `config.toml` wants.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wanted: Option<String>,
}

/// `packages/list` result.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackagesListResult {
    /// Every package Ruvi knows.
    pub packages: Vec<PackageInfo>,
}

/// What `packages/run` does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PackageOp {
    /// Install the locked or catalog version.
    Install,
    /// Move to the newest allowed version.
    Update,
    /// Remove.
    Remove,
    /// Go back to the previous version.
    Rollback,
}

/// `packages/run` parameters. Runs in the background; the result arrives
/// when the job ends. Ruvi asks the user to confirm `remove` of anything and
/// every operation on a plugin.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackagesRunParams {
    /// Operation.
    pub op: PackageOp,
    /// Kind.
    pub kind: PackageKind,
    /// Package names.
    pub names: Vec<String>,
}

/// Outcome of one package in `packages/run`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackageChange {
    /// Name.
    pub name: String,
    /// `true` when it worked.
    pub ok: bool,
    /// What happened (`installed 1.2.0`, or the error).
    pub message: String,
}

/// `packages/run` result.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackagesRunResult {
    /// One entry per name.
    pub changes: Vec<PackageChange>,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn every_plugin_method_has_an_access_rule() {
        for m in PLUGIN_METHODS {
            assert!(plugin_method_access(m).is_some(), "{m}");
        }
        assert_eq!(plugin_method_access("editor/eval"), None);
        assert_eq!(
            plugin_method_access(methods::INITIALIZE),
            None,
            "host-side only"
        );
    }

    #[test]
    fn only_log_is_open() {
        let open: Vec<_> = PLUGIN_METHODS
            .iter()
            .filter(|m| plugin_method_access(m) == Some(Access::Open))
            .collect();
        assert_eq!(open, [&methods::LOG]);
        assert_eq!(
            plugin_method_access(methods::PACKAGES_RUN),
            Some(Access::Needs(Capability::PackagesWrite))
        );
        assert_eq!(
            plugin_method_access(methods::EDITOR_EDIT),
            Some(Access::Needs(Capability::EditorWrite))
        );
    }

    #[test]
    fn capabilities_are_kebab_case_on_the_wire() {
        for c in Capability::ALL {
            assert_eq!(serde_json::to_value(c).unwrap(), json!(c.name()));
        }
    }

    #[test]
    fn initialize_matches_the_documented_shape() {
        let p: InitializeParams = serde_json::from_value(json!({
            "protocolVersion": 1,
            "ruviVersion": "0.1.0",
            "name": "store",
            "granted": ["ui", "packages-read"],
            "dataDir": "/home/u/.local/share/ruvi/plugin-data/store"
        }))
        .unwrap();
        assert_eq!(p.granted, [Capability::Ui, Capability::PackagesRead]);
        assert_eq!(p.root, None);
        let r: InitializeResult = serde_json::from_value(json!({ "protocolVersion": 1 })).unwrap();
        assert_eq!(r.subscribe, [] as [&str; 0]);
    }

    #[test]
    fn a_view_is_declarative_and_uses_named_styles() {
        let v: View = serde_json::from_value(json!({
            "kind": "panel-right",
            "title": "Store",
            "list": true,
            "lines": [[{ "text": "rust", "style": "accent" }, { "text": " installed", "style": "ok" }]],
            "keys": [{ "key": "i", "action": "install", "desc": "install" }]
        }))
        .unwrap();
        assert_eq!(v.kind, ViewKind::PanelRight);
        assert_eq!(v.lines[0][1].style, Style::Ok);
        assert_eq!(v.width, None, "size falls back to Ruvi's config");
        let u: UiUpdateParams = serde_json::from_value(json!({ "view": 3, "lines": [] })).unwrap();
        assert_eq!(u.view, ViewId(3));
        assert!(
            serde_json::from_value::<Span>(json!({ "text": "x", "style": "#ff0000" })).is_err()
        );
    }

    #[test]
    fn edits_round_trip() {
        let p = EditorEditParams {
            buffer: BufferRef(1),
            version: 7,
            edits: vec![TextEdit {
                start: Position { line: 0, col: 0 },
                end: Position { line: 0, col: 3 },
                text: "let".into(),
            }],
        };
        let back: EditorEditParams =
            serde_json::from_value(serde_json::to_value(&p).unwrap()).unwrap();
        assert_eq!(back, p);
    }

    #[test]
    fn package_ops_use_plain_words() {
        let p: PackagesRunParams = serde_json::from_value(json!({
            "op": "install", "kind": "server", "names": ["taplo"]
        }))
        .unwrap();
        assert_eq!((p.op, p.kind), (PackageOp::Install, PackageKind::Server));
    }
}
