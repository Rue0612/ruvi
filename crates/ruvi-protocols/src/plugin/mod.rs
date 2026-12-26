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

mod chat;
mod editor;
mod flow;
mod home;
mod input;
mod packages;
mod pending;
mod review;
mod ui;

use std::path::PathBuf;

pub use ruvi_core::plugin_api::{Capability, EVENT_NAMES, PROTOCOL_VERSION};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub use self::chat::{
    ChatAppendParams, ChatBlock, ChatBlockKind, ChatBlockRef, ChatMapParams, ChatOpenParams,
    ChatPendingParams, ChatPlaceParams, ChatUpdateParams, ChatWriteParams,
};
pub use self::editor::{
    BufferInfo, BufferRef, DiagnosticSeverity, EditorDiagnosticsParams, EditorDiagnosticsResult,
    EditorEditParams, EditorEditResult, EditorEventParams, EditorOpenParams, EditorOpenResult,
    EditorStateResult, EditorTextParams, EditorTextResult, OpenTarget, PluginDiagnostic,
    PluginSelection, Position, StreamCloseParams, StreamOpenParams, StreamOpenResult, StreamRef,
    StreamWriteParams, SubscribeParams, TabFocusParams, TabOpenParams, TabOpenResult, TabRef,
    TextEdit,
};
pub use self::flow::{
    FlowAction, FlowBorder, FlowCard, FlowEdge, FlowEdgeEnds, FlowFilter, FlowFilterUpdate,
    FlowGroup, FlowId, FlowLayout, FlowNode, FlowNodeKind, FlowPlace, FlowProgress, FlowSpan,
    FlowStyle, FlowTarget, FlowViewMode, UiFlowActionParams, UiFlowCloseParams, UiFlowClosedParams,
    UiFlowFocusParams, UiFlowOpenParams, UiFlowOpenResult, UiFlowUpdateParams,
};
pub use self::home::{
    HomeActionParams, HomeCloseParams, HomeContent, HomeItem, HomeItemKind, HomeUpdateParams,
};
pub use self::input::{
    InputRef, UiInputKeyParams, UiInputOpenParams, UiInputOpenResult, UiInputRefParams,
    UiInputRestoreParams, UiInputStatusParams, UiInputSubmitParams,
};
pub use self::packages::{
    PackageChange, PackageInfo, PackageKind, PackageOp, PackagesListResult, PackagesRunParams,
    PackagesRunResult,
};
pub use self::pending::{UiPendingItem, UiPendingOpenParams, UiPendingParams};
pub use self::review::{
    RejectionReason, ReviewAppliedFile, ReviewDecision, ReviewFileChange, ReviewFocusParams,
    ReviewId, ReviewLayout, ReviewProposeParams, ReviewProposeResult, ReviewResolvedParams,
    ReviewUndoneFile, ReviewUndoneParams, ReviewUpdateParams,
};
pub use self::ui::{
    ConfirmChoice, HomeCommand, HomeShowParams, Level, MessageParams, Span, Style, UiConfirmParams,
    UiConfirmResult, UiKeyParams, UiOpenResult, UiUpdateParams, View, ViewId, ViewKey, ViewKind,
    ViewRef,
};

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
    /// Ruvi → plugin request: values for the argument being typed after one
    /// of the plugin's commands (only for commands declared with
    /// `complete = true`, only while the plugin runs).
    pub const COMMAND_COMPLETE: &str = "command/complete";
    /// Ruvi → plugin notification: an editor event the plugin subscribed to.
    pub const EDITOR_EVENT: &str = "editor/event";
    /// Ruvi → plugin notification: a key bound by a plugin view was pressed.
    pub const UI_KEY: &str = "ui/key";
    /// Ruvi → plugin notification: the user closed a plugin view.
    pub const UI_CLOSED: &str = "ui/closed";
    /// Ruvi → plugin notification: `config.toml`'s `home` names this plugin
    /// and Ruvi started without a file, so it may open a `home` view now.
    /// Params: [`HomeShowParams`](super::HomeShowParams).
    pub const HOME_SHOW: &str = "home/show";
    /// Ruvi → plugin notification: the user finished or cancelled a review.
    pub const REVIEW_RESOLVED: &str = "review/resolved";
    /// Ruvi → plugin notification: code the user accepted in a finished review
    /// left their files, or came back.
    pub const REVIEW_UNDONE: &str = "review/undone";
    /// Ruvi → plugin notification: the user triggered an action in a flow overlay.
    pub const UI_FLOW_ACTION: &str = "ui/flow/action";
    /// Ruvi → plugin notification: the user closed a flow overlay.
    pub const UI_FLOW_CLOSED: &str = "ui/flow/closed";
    /// Ruvi → plugin notification: the user sent the text of a docked input.
    pub const UI_INPUT_SUBMIT: &str = "ui/input/submit";
    /// Ruvi → plugin notification: a docked input closed (its tab closed).
    pub const UI_INPUT_CLOSED: &str = "ui/input/closed";

    /// Plugin → Ruvi request: open a float or panel.
    pub const UI_OPEN: &str = "ui/open";
    /// Plugin → Ruvi request: replace the content of an open view.
    pub const UI_UPDATE: &str = "ui/update";
    /// Plugin → Ruvi request: close a view.
    pub const UI_CLOSE: &str = "ui/close";
    /// Plugin → Ruvi request: show a message on the command line.
    pub const UI_NOTIFY: &str = "ui/notify";
    /// Plugin → Ruvi request: ask the user a choice question.
    pub const UI_CONFIRM: &str = "ui/confirm";
    /// Plugin → Ruvi request: open a composable flow overlay.
    pub const UI_FLOW_OPEN: &str = "ui/flow/open";
    /// Plugin → Ruvi request: replace or patch an open flow overlay.
    pub const UI_FLOW_UPDATE: &str = "ui/flow/update";
    /// Plugin → Ruvi request: jump to a node or switch mode in a flow overlay.
    pub const UI_FLOW_FOCUS: &str = "ui/flow/focus";
    /// Plugin → Ruvi request: close a flow overlay.
    pub const UI_FLOW_CLOSE: &str = "ui/flow/close";
    /// Plugin → Ruvi request: dock a text box at the bottom of a plugin tab.
    pub const UI_INPUT_OPEN: &str = "ui/input/open";
    /// Plugin → Ruvi request: remove a docked input.
    pub const UI_INPUT_CLOSE: &str = "ui/input/close";
    /// Plugin → Ruvi request: add an Ex command at run time.
    pub const COMMAND_REGISTER: &str = "command/register";
    /// Plugin → Ruvi request: the active buffer, cursor, mode and open buffers.
    pub const EDITOR_STATE: &str = "editor/state";
    /// Plugin → Ruvi request: text of a buffer (or some of its lines).
    pub const EDITOR_TEXT: &str = "editor/text";
    /// Plugin → Ruvi request: open a file in the editor.
    pub const EDITOR_OPEN: &str = "editor/open";
    /// Plugin → Ruvi request: query diagnostics for one or all buffers.
    pub const EDITOR_DIAGNOSTICS: &str = "editor/diagnostics";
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
    /// Plugin → Ruvi request: propose edits for the user to review.
    pub const REVIEW_PROPOSE: &str = "review/propose";
    /// Plugin → Ruvi request: propose an open review again, because the user's
    /// files changed.
    pub const REVIEW_UPDATE: &str = "review/update";
    /// Plugin → Ruvi request: focus a file, hunk, layout or note in a review.
    pub const REVIEW_FOCUS: &str = "review/focus";
    /// Plugin → Ruvi request: open a tab rooted at a directory.
    pub const TAB_OPEN: &str = "tab/open";
    /// Plugin → Ruvi request: go to a tab the plugin opened.
    pub const TAB_FOCUS: &str = "tab/focus";
    /// Plugin → Ruvi request: add blocks at the end of a tab's chat.
    pub const CHAT_APPEND: &str = "chat/append";
    /// Plugin → Ruvi request: add text at the end of a chat block.
    pub const CHAT_WRITE: &str = "chat/write";
    /// Plugin → Ruvi request: replace a chat block's text.
    pub const CHAT_UPDATE: &str = "chat/update";
    /// Plugin → Ruvi request: say which chat blocks wait for the user.
    pub const CHAT_PENDING: &str = "chat/pending";
    /// Plugin → Ruvi request: say where a tab's chat is on the plugin's map.
    pub const CHAT_PLACE: &str = "chat/place";
    /// Ruvi → plugin notification: the user wants a chat's card on the map.
    pub const CHAT_MAP: &str = "chat/map";
    /// Plugin → Ruvi request: say what waits for the user outside open chats.
    pub const UI_PENDING: &str = "ui/pending";
    /// Ruvi → plugin notification: the user chose something that waits.
    pub const UI_PENDING_OPEN: &str = "ui/pending/open";
    /// Ruvi → plugin notification: the user opened a chat block.
    pub const CHAT_OPEN: &str = "chat/open";
    /// Plugin → Ruvi request: replace what a home tab shows.
    pub const HOME_UPDATE: &str = "home/update";
    /// Plugin → Ruvi request: close a home tab.
    pub const HOME_CLOSE: &str = "home/close";
    /// Ruvi → plugin notification: the user chose a line of a home's menu.
    pub const HOME_ACTION: &str = "home/action";
    /// Plugin → Ruvi request: put a text back in a docked tab input.
    pub const UI_INPUT_RESTORE: &str = "ui/input/restore";
    /// Plugin → Ruvi request: say what the statusline shows for a tab input.
    pub const UI_INPUT_STATUS: &str = "ui/input/status";
    /// Ruvi → plugin notification: the user pressed one of an input's keys.
    pub const UI_INPUT_KEY: &str = "ui/input/key";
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
    /// Only a plugin granted every capability in this slice.
    Needs(&'static [Capability]),
    /// A plugin granted every capability in `all` may call it on anything;
    /// one granted only `owned` may call it on what it owns (the transcript
    /// buffer of a tab it opened, decision 0022), which the host checks.
    Scoped {
        /// Capabilities that allow any target.
        all: &'static [Capability],
        /// Capabilities that allow the plugin's own targets.
        owned: &'static [Capability],
    },
}

/// The permission a plugin → Ruvi method needs; `None` for an unknown method.
///
/// This table is the single place that maps methods to permissions; the host
/// checks it before it looks at the parameters.
#[must_use]
pub fn plugin_method_access(method: &str) -> Option<Access> {
    use methods as m;
    const UI: &[Capability] = &[Capability::Ui];
    const UI_AND_PROJECT_READ: &[Capability] = &[Capability::Ui, Capability::ProjectRead];
    const EDITOR_READ: &[Capability] = &[Capability::EditorRead];
    const EDITOR_WRITE: &[Capability] = &[Capability::EditorWrite];
    const REVIEW: &[Capability] = &[Capability::Review];
    const PACKAGES_READ: &[Capability] = &[Capability::PackagesRead];
    const PACKAGES_WRITE: &[Capability] = &[Capability::PackagesWrite];

    let access = match method {
        m::LOG => Access::Open,
        m::UI_OPEN
        | m::UI_UPDATE
        | m::UI_CLOSE
        | m::UI_NOTIFY
        | m::UI_CONFIRM
        | m::UI_FLOW_OPEN
        | m::UI_FLOW_UPDATE
        | m::UI_FLOW_FOCUS
        | m::UI_FLOW_CLOSE
        | m::UI_INPUT_OPEN
        | m::UI_INPUT_CLOSE
        | m::COMMAND_REGISTER
        | m::TAB_OPEN
        | m::TAB_FOCUS
        | m::CHAT_APPEND
        | m::CHAT_WRITE
        | m::CHAT_UPDATE
        | m::CHAT_PENDING
        | m::CHAT_PLACE
        | m::UI_PENDING
        | m::HOME_UPDATE
        | m::HOME_CLOSE
        | m::UI_INPUT_RESTORE
        | m::UI_INPUT_STATUS => Access::Needs(UI),
        m::EDITOR_OPEN => Access::Needs(UI_AND_PROJECT_READ),
        m::EDITOR_STATE | m::EDITOR_TEXT | m::EDITOR_SUBSCRIBE | m::EDITOR_DIAGNOSTICS => {
            Access::Needs(EDITOR_READ)
        }
        m::EDITOR_EDIT => Access::Needs(EDITOR_WRITE),
        m::EDITOR_STREAM_OPEN | m::EDITOR_STREAM_WRITE | m::EDITOR_STREAM_CLOSE => Access::Scoped {
            all: EDITOR_WRITE,
            owned: UI,
        },
        m::REVIEW_PROPOSE | m::REVIEW_UPDATE | m::REVIEW_FOCUS => Access::Needs(REVIEW),
        m::PACKAGES_LIST => Access::Needs(PACKAGES_READ),
        m::PACKAGES_RUN => Access::Needs(PACKAGES_WRITE),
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
    methods::UI_CONFIRM,
    methods::UI_FLOW_OPEN,
    methods::UI_FLOW_UPDATE,
    methods::UI_FLOW_FOCUS,
    methods::UI_FLOW_CLOSE,
    methods::UI_INPUT_OPEN,
    methods::UI_INPUT_CLOSE,
    methods::COMMAND_REGISTER,
    methods::EDITOR_STATE,
    methods::EDITOR_TEXT,
    methods::EDITOR_OPEN,
    methods::EDITOR_DIAGNOSTICS,
    methods::EDITOR_EDIT,
    methods::EDITOR_SUBSCRIBE,
    methods::EDITOR_STREAM_OPEN,
    methods::EDITOR_STREAM_WRITE,
    methods::EDITOR_STREAM_CLOSE,
    methods::REVIEW_PROPOSE,
    methods::REVIEW_UPDATE,
    methods::REVIEW_FOCUS,
    methods::TAB_OPEN,
    methods::TAB_FOCUS,
    methods::CHAT_APPEND,
    methods::CHAT_WRITE,
    methods::CHAT_UPDATE,
    methods::CHAT_PENDING,
    methods::CHAT_PLACE,
    methods::UI_PENDING,
    methods::HOME_UPDATE,
    methods::HOME_CLOSE,
    methods::UI_INPUT_RESTORE,
    methods::UI_INPUT_STATUS,
    methods::PACKAGES_LIST,
    methods::PACKAGES_RUN,
    methods::LOG,
];

// ---------------------------------------------------------------------------
// Life cycle

fn default_config() -> Value {
    Value::Object(Map::new())
}

/// `initialize` parameters.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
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
    /// Merged global and per-project plugin configuration (`{}` when empty).
    #[serde(default = "default_config")]
    pub config: Value,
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
    /// Values offered for the first argument, like the manifest's `args`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<CommandArg>,
    /// Whether Ruvi may ask `command/complete` for this command.
    #[serde(default)]
    pub complete: bool,
}

/// One value an argument can take, with what it means.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandArg {
    /// The value, one word (`claude-1`).
    pub name: String,
    /// Shown next to it in completion.
    #[serde(default)]
    pub desc: String,
}

/// `command/complete` parameters (Ruvi → plugin).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandCompleteParams {
    /// Command name without the `:` (`Harness`).
    pub name: String,
    /// What is typed after the command name, up to the cursor, not trimmed:
    /// the argument being completed is the text after its last whitespace
    /// (empty right after a space).
    pub args: String,
}

/// `command/complete` result: every value the argument being typed can
/// take. Ruvi filters and ranks them by what is typed, so a plugin may
/// return them all; it keeps the first [`MAX_COMPLETE_ITEMS`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandCompleteResult {
    /// The values, best first.
    #[serde(default)]
    pub items: Vec<CommandArg>,
}

/// Most values Ruvi keeps from one `command/complete` answer.
pub const MAX_COMPLETE_ITEMS: usize = 1000;

/// 0-based inclusive line range.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LineRange {
    /// First line.
    pub start: usize,
    /// Last line (inclusive).
    pub end: usize,
}

#[cfg(test)]
mod tests;
