//! The external plugin protocol, version [`PROTOCOL_VERSION`] (T7.1).
//!
//! A plugin is a separate program, written in any language. Ruvi starts it
//! with its stdin and stdout connected to Ruvi and speaks **JSON-RPC 2.0**
//! over `Content-Length` framing ([`crate::framing`]). The plugin's stderr
//! goes to Ruvi's log.
//!
//! This module defines the canonical wire types, method names, and error
//! codes shared by Ruvi and external plugins. The full description, with
//! examples, is `:help plugin-api` (`crates/ruvi/docs/plugin-api.md`).
//!
//! # Life cycle
//!
//! 1. Ruvi → plugin `initialize` ([`InitializeParams`] → [`InitializeResult`]).
//! 2. Ruvi → plugin `initialized` (notification). The plugin may now call Ruvi.
//! 3. Calls in both directions.
//! 4. Ruvi → plugin `shutdown` (request), then `exit` (notification).
//!
//! # Positions
//!
//! Lines and columns are 0-based. A column counts Unicode scalar values
//! (`char`s), not bytes or UTF-16 units, so every language can index a line
//! without extra work.

mod browser;
mod capability;
mod chat;
mod editor;
mod flow;
mod flow_card;
mod flow_layout;
mod flow_paths;
mod help;
mod home;
mod input;
pub mod methods;
mod packages;
mod pending;
mod pull_request;
mod review;
mod service;
mod ui;

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub use self::browser::{BrowserOpenParams, BrowserOpenResult};
pub use self::capability::{
    Capability, EVENT_NAMES, PROTOCOL_VERSION, STATE_EVENT_NAMES, UnknownCapability,
};
pub use self::chat::{
    ChatAppendParams, ChatBlock, ChatBlockKind, ChatBlockRef, ChatMapParams, ChatOpenParams,
    ChatPendingParams, ChatPlaceParams, ChatSubject, ChatTask, ChatTaskState, ChatUpdateParams,
    ChatWriteParams,
};
pub use self::editor::{
    BufferInfo, BufferRef, DiagnosticSeverity, EditorDiagnosticsParams, EditorDiagnosticsResult,
    EditorDiagnosticsSetParams, EditorEditParams, EditorEditResult, EditorEventParams,
    EditorOpenParams, EditorOpenResult, EditorStateResult, EditorTextParams, EditorTextResult,
    OpenTarget, PluginDiagnostic, PluginSelection, Position, SetDiagnostic, StreamCloseParams,
    StreamOpenParams, StreamOpenResult, StreamRef, StreamWriteParams, SubscribeParams,
    TabFocusParams, TabOpenParams, TabOpenResult, TabRef, TextEdit,
};
pub use self::flow::{
    FlowAction, FlowEdge, FlowEdgeEnds, FlowFilter, FlowFilterUpdate, FlowGroup, FlowId, FlowNode,
    FlowNodeKind, FlowStyle, FlowTarget, FlowViewMode, UiFlowActionParams, UiFlowCloseParams,
    UiFlowClosedParams, UiFlowFocusParams, UiFlowOpenParams, UiFlowOpenResult, UiFlowUpdateParams,
};
pub use self::flow_card::{FlowBorder, FlowCard, FlowDetail, FlowPlace, FlowProgress, FlowSpan};
pub use self::flow_layout::{FlowColumn, FlowLayout, FlowMapAction};
pub use self::flow_paths::{FlowPath, FlowPathStep};
pub use self::help::{HelpCommand, HelpKey, HelpKeysResult, HelpTopic, HelpTopicsResult};
pub use self::home::{
    HomeActionParams, HomeCloseParams, HomeContent, HomeItem, HomeItemKind, HomeUpdateParams,
};
pub use self::input::{
    InputRef, InputSubject, UiInputKeyParams, UiInputOpenParams, UiInputOpenResult,
    UiInputRefParams, UiInputRestoreParams, UiInputStatusParams, UiInputSubjectParams,
    UiInputSubmitParams,
};
pub use self::packages::{
    PackageChange, PackageInfo, PackageKind, PackageOp, PackagesListResult, PackagesRunParams,
    PackagesRunResult,
};
pub use self::pending::{UiPendingItem, UiPendingOpenParams, UiPendingParams};
pub use self::pull_request::{
    MAX_LISTED_PULLS, PullRequestCommentParams, PullRequestCommentResult, PullRequestInfo,
    PullRequestListParams, PullRequestListResult, PullRequestOpenParams, PullRequestOpenResult,
    PullRequestState, PullRequestStateParams, PullRequestStateResult,
};
pub use self::review::{
    MAX_LIST_NAME, RejectionReason, ReviewAppliedFile, ReviewBase, ReviewBodyPart,
    ReviewBodyTarget, ReviewContinues, ReviewDecision, ReviewFileChange, ReviewFocusParams,
    ReviewId, ReviewLayout, ReviewProposeParams, ReviewProposeResult, ReviewPullRequest,
    ReviewPullRequestParams, ReviewPullRequestPlan, ReviewResolvedParams, ReviewSide,
    ReviewUndoneFile, ReviewUndoneParams, ReviewUpdateParams,
};
pub use self::service::{ServiceStartResult, ServiceState};
pub use self::ui::{
    ConfirmChoice, ConfirmKind, FieldMask, HomeCommand, HomeShowParams, Level, MessageParams, Span,
    Style, UiClosedParams, UiConfirmParams, UiConfirmResult, UiFieldSubmitParams, UiKeyParams,
    UiOpenResult, UiResizedParams, UiUpdateParams, View, ViewCard, ViewCopy, ViewDetail, ViewField,
    ViewId, ViewKey, ViewKind, ViewRef,
};

/// JSON-RPC error code: invalid JSON was received.
pub const PARSE_ERROR: i64 = -32700;

/// JSON-RPC error code: the JSON sent is not a valid request object.
pub const INVALID_REQUEST: i64 = -32600;

/// JSON-RPC error code: the method does not exist or is not available.
pub const METHOD_NOT_FOUND: i64 = -32601;

/// JSON-RPC error code: invalid method parameters.
pub const INVALID_PARAMS: i64 = -32602;

/// JSON-RPC error code: internal JSON-RPC error.
pub const INTERNAL_ERROR: i64 = -32603;

/// JSON-RPC error code for a call the plugin has no permission for. Inside
/// the range JSON-RPC reserves for implementation-defined server errors.
pub const PERMISSION_DENIED: i64 = -32010;

/// JSON-RPC error code for an edit whose `version` is no longer the buffer's.
pub const STALE_VERSION: i64 = -32011;

/// JSON-RPC error code for a review that can't continue the pull request it
/// names: propose it against the user's files then.
pub const PULL_REQUEST_REFUSED: i64 = -32012;

/// Default largest message (frame body) Ruvi accepts from a plugin.
pub const DEFAULT_MAX_MESSAGE_LEN: usize = 8 * 1024 * 1024;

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
    /// Where the plugin's service for this project answers. Nobody listens
    /// there while the service is off. `None` when Ruvi doesn't run it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service_socket: Option<PathBuf>,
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
