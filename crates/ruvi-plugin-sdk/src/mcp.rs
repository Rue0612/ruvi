//! Pure-`std` MCP JSON-RPC 2.0 dispatch core.
//!
//! Routes `initialize`, `ping`, `tools/list`, and `tools/call`, performs
//! protocol version negotiation, and enforces an optional pre-initialization
//! check while leaving `tools/call` execution (synchronous or threaded) to
//! the caller.

use serde::Deserialize;
use serde_json::{Value, json};

use crate::jsonrpc::{
    INVALID_PARAMS, INVALID_REQUEST, METHOD_NOT_FOUND, error_response, response, result_response,
};

/// Server metadata advertised in the MCP `initialize` result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ServerInfo<'a> {
    /// Server name reported under `serverInfo.name`.
    pub name: &'a str,
    /// Server version reported under `serverInfo.version`.
    pub version: &'a str,
}

/// Static configuration for an [`McpDispatcher`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct McpConfig<'a> {
    /// Server name and version advertised during `initialize`.
    pub server: ServerInfo<'a>,
    /// Fallback MCP protocol version when the client omits or asks for an
    /// unsupported revision.
    pub default_version: &'a str,
    /// MCP protocol revisions negotiated verbatim when requested by a client.
    pub supported_versions: &'a [&'a str],
    /// Optional instructions string included in the `initialize` result.
    pub instructions: Option<&'a str>,
    /// When `true`, `tools/list` and `tools/call` are rejected with
    /// [`INVALID_REQUEST`] until `initialize` succeeds.
    pub require_initialize: bool,
}

/// Client metadata sent inside MCP `initialize` parameters.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct ClientInfo {
    /// Client name, when provided.
    #[serde(default)]
    pub name: String,
    /// Client version, when provided.
    #[serde(default)]
    pub version: String,
}

/// Parsed parameters of an MCP `initialize` request.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InitializeParams {
    /// Protocol revision requested by the client, if any.
    #[serde(default)]
    pub protocol_version: Option<String>,
    /// Client name and version, if any.
    #[serde(default)]
    pub client_info: ClientInfo,
}

/// Action returned by [`McpDispatcher::dispatch`] for one incoming JSON-RPC
/// message.
#[derive(Clone, Debug, PartialEq)]
pub enum DispatchAction {
    /// A notification (no `id`): no response should be sent.
    Silent,
    /// An immediate JSON-RPC response ready to send back to the peer.
    Reply(Value),
    /// A `tools/call` request that passed routing and initialization checks
    /// and is ready for the server to execute (synchronously or on a worker
    /// thread).
    ToolCall {
        /// Request `id` to echo in the response.
        id: Value,
        /// Request `params` (`Value::Null` when absent).
        params: Value,
    },
}

/// Negotiates an MCP protocol revision against `supported`, falling back to
/// `default` when `requested` is absent or unsupported.
#[must_use]
pub fn negotiate_version<'a>(
    requested: Option<&str>,
    supported: &[&'a str],
    default: &'a str,
) -> &'a str {
    requested
        .and_then(|v| supported.iter().copied().find(|&s| s == v))
        .unwrap_or(default)
}

/// Stateful per-connection MCP JSON-RPC dispatcher.
#[derive(Clone, Debug)]
pub struct McpDispatcher<'a> {
    config: McpConfig<'a>,
    initialized: bool,
}

impl<'a> McpDispatcher<'a> {
    /// Creates a new uninitialized dispatcher for `config`.
    #[must_use]
    pub const fn new(config: McpConfig<'a>) -> Self {
        Self {
            config,
            initialized: false,
        }
    }

    /// Returns `true` once an `initialize` request has succeeded on this
    /// dispatcher.
    #[must_use]
    pub const fn is_initialized(&self) -> bool {
        self.initialized
    }

    /// Dispatches one parsed JSON-RPC message.
    ///
    /// - Notifications (messages without `id`) yield [`DispatchAction::Silent`].
    /// - `ping`, `initialize`, `tools/list`, and protocol errors yield
    ///   [`DispatchAction::Reply`].
    /// - `tools/call` yields [`DispatchAction::ToolCall`] so callers can run
    ///   the tool inline or on a worker thread.
    pub fn dispatch(
        &mut self,
        message: &Value,
        tools_list: impl FnOnce() -> Value,
        on_initialize: impl FnOnce(&InitializeParams) -> Result<(), (i64, String)>,
    ) -> DispatchAction {
        let Some(id) = message.get("id") else {
            return DispatchAction::Silent;
        };
        let Some(method) = message.get("method").and_then(Value::as_str) else {
            return DispatchAction::Reply(error_response(
                id,
                INVALID_REQUEST,
                "JSON-RPC request must include method",
            ));
        };
        let params = message.get("params").cloned().unwrap_or(Value::Null);
        match method {
            "ping" => DispatchAction::Reply(response(id, &json!({}))),
            "initialize" => {
                let outcome = self.handle_initialize(params, on_initialize);
                self.initialized |= outcome.is_ok();
                DispatchAction::Reply(result_response(id, outcome))
            }
            "tools/list" | "tools/call" if self.config.require_initialize && !self.initialized => {
                DispatchAction::Reply(error_response(
                    id,
                    INVALID_REQUEST,
                    "MCP session is not initialized; call initialize first",
                ))
            }
            "tools/list" => DispatchAction::Reply(response(id, &tools_list())),
            "tools/call" => DispatchAction::ToolCall {
                id: id.clone(),
                params,
            },
            _ => DispatchAction::Reply(error_response(
                id,
                METHOD_NOT_FOUND,
                &format!("unknown method `{method}`"),
            )),
        }
    }

    fn handle_initialize(
        &self,
        params: Value,
        on_initialize: impl FnOnce(&InitializeParams) -> Result<(), (i64, String)>,
    ) -> Result<Value, (i64, String)> {
        let request: InitializeParams = if params.is_null() {
            InitializeParams::default()
        } else {
            serde_json::from_value(params)
                .map_err(|err| (INVALID_PARAMS, format!("invalid initialize params: {err}")))?
        };
        on_initialize(&request)?;
        let version = negotiate_version(
            request.protocol_version.as_deref(),
            self.config.supported_versions,
            self.config.default_version,
        );
        let mut result = json!({
            "protocolVersion": version,
            "capabilities": { "tools": {} },
            "serverInfo": {
                "name": self.config.server.name,
                "version": self.config.server.version,
            },
        });
        if let Some(instructions) = self.config.instructions {
            result["instructions"] = Value::String(instructions.to_owned());
        }
        Ok(result)
    }
}

#[cfg(test)]
#[path = "mcp_tests.rs"]
mod tests;
