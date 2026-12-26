//! JSON-RPC 2.0 messages as used by LSP (and Ruvi's control socket).
//!
//! A frame body from [`crate::codec`] decodes into exactly one [`Message`]:
//! a [`Request`] (has `id` and `method`), a [`Notification`] (`method`, no
//! `id`) or a [`Response`] (`id` plus `result` or `error`). Batches are not
//! part of LSP and are rejected.
//!
//! `params` and `result` stay as [`serde_json::Value`] here; the typed
//! `lsp-types` layer sits on top in the LSP client.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use thiserror::Error;

/// Standard and LSP-specific JSON-RPC error codes.
pub mod error_codes {
    /// Invalid JSON was received.
    pub const PARSE_ERROR: i64 = -32700;
    /// The JSON sent is not a valid request object.
    pub const INVALID_REQUEST: i64 = -32600;
    /// The method does not exist or is not available.
    pub const METHOD_NOT_FOUND: i64 = -32601;
    /// Invalid method parameters.
    pub const INVALID_PARAMS: i64 = -32602;
    /// Internal JSON-RPC error.
    pub const INTERNAL_ERROR: i64 = -32603;
    /// LSP: the request was cancelled by the client (`$/cancelRequest`).
    pub const REQUEST_CANCELLED: i64 = -32800;
    /// LSP: the document changed while the request ran; the result is stale.
    pub const CONTENT_MODIFIED: i64 = -32801;
    /// LSP: the server cancelled the request.
    pub const SERVER_CANCELLED: i64 = -32802;
    /// LSP: the request failed although its parameters were valid.
    pub const REQUEST_FAILED: i64 = -32803;
}

/// A request id: LSP allows integers or strings.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(untagged)]
pub enum RequestId {
    /// Integer id (what Ruvi sends).
    Number(i64),
    /// String id (some servers use these for server-to-client requests).
    String(String),
}

impl From<i64> for RequestId {
    fn from(id: i64) -> Self {
        Self::Number(id)
    }
}

impl From<String> for RequestId {
    fn from(id: String) -> Self {
        Self::String(id)
    }
}

impl std::fmt::Display for RequestId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Number(n) => write!(f, "{n}"),
            Self::String(s) => write!(f, "{s:?}"),
        }
    }
}

/// A call that expects a [`Response`] with the same id.
#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    /// Correlates the response.
    pub id: RequestId,
    /// Method name, e.g. `textDocument/hover`.
    pub method: String,
    /// Parameters (object or array), if any.
    pub params: Option<Value>,
}

/// A one-way message with no response.
#[derive(Clone, Debug, PartialEq)]
pub struct Notification {
    /// Method name, e.g. `textDocument/didChange`.
    pub method: String,
    /// Parameters (object or array), if any.
    pub params: Option<Value>,
}

/// The `error` member of a failed response.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Error)]
#[error("JSON-RPC error {code}: {message}")]
pub struct ResponseError {
    /// One of [`error_codes`] or a server-defined code.
    pub code: i64,
    /// Human-readable description.
    pub message: String,
    /// Extra server-defined data.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

impl ResponseError {
    /// Builds an error without `data`.
    #[must_use]
    pub fn new(code: i64, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            data: None,
        }
    }
}

/// The reply to a [`Request`].
#[derive(Clone, Debug, PartialEq)]
pub struct Response {
    /// Id of the request this answers; `None` only for errors about a
    /// message whose id could not be read (JSON-RPC sends `"id": null`).
    pub id: Option<RequestId>,
    /// `result` on success (may be `null`), `error` on failure.
    pub result: Result<Value, ResponseError>,
}

/// Any JSON-RPC 2.0 message.
#[derive(Clone, Debug, PartialEq)]
pub enum Message {
    /// See [`Request`].
    Request(Request),
    /// See [`Notification`].
    Notification(Notification),
    /// See [`Response`].
    Response(Response),
}

/// Why a frame body is not a valid JSON-RPC message.
#[derive(Debug, Error)]
pub enum MessageError {
    /// The body is not JSON.
    #[error("invalid JSON: {0}")]
    Json(#[from] serde_json::Error),
    /// The body is JSON but not a JSON-RPC 2.0 message.
    #[error("invalid JSON-RPC message: {0}")]
    Invalid(String),
}

impl MessageError {
    /// The JSON-RPC error code to answer this with.
    #[must_use]
    pub const fn code(&self) -> i64 {
        match self {
            Self::Json(_) => error_codes::PARSE_ERROR,
            Self::Invalid(_) => error_codes::INVALID_REQUEST,
        }
    }
}

fn invalid(msg: impl Into<String>) -> MessageError {
    MessageError::Invalid(msg.into())
}

fn parse_id(value: Value) -> Result<RequestId, MessageError> {
    match value {
        Value::Number(n) => n
            .as_i64()
            .map(RequestId::Number)
            .ok_or_else(|| invalid(format!("id {n} is not an integer"))),
        Value::String(s) => Ok(RequestId::String(s)),
        other => Err(invalid(format!(
            "id must be an integer or string, got {other}"
        ))),
    }
}

fn parse_params(value: Option<Value>) -> Result<Option<Value>, MessageError> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(v @ (Value::Object(_) | Value::Array(_))) => Ok(Some(v)),
        Some(other) => Err(invalid(format!(
            "params must be an object or array, got {other}"
        ))),
    }
}

impl Message {
    /// Builds a request.
    pub fn request(
        id: impl Into<RequestId>,
        method: impl Into<String>,
        params: Option<Value>,
    ) -> Self {
        Self::Request(Request {
            id: id.into(),
            method: method.into(),
            params,
        })
    }

    /// Builds a notification.
    pub fn notification(method: impl Into<String>, params: Option<Value>) -> Self {
        Self::Notification(Notification {
            method: method.into(),
            params,
        })
    }

    /// Builds a successful response.
    #[must_use]
    pub fn response_ok(id: RequestId, result: Value) -> Self {
        Self::Response(Response {
            id: Some(id),
            result: Ok(result),
        })
    }

    /// Builds an error response.
    #[must_use]
    pub fn response_err(id: Option<RequestId>, error: ResponseError) -> Self {
        Self::Response(Response {
            id,
            result: Err(error),
        })
    }

    /// Decodes one frame body.
    ///
    /// # Errors
    ///
    /// Returns [`MessageError`] if the body is not JSON or not a single
    /// JSON-RPC 2.0 request, notification or response.
    pub fn from_slice(body: &[u8]) -> Result<Self, MessageError> {
        match serde_json::from_slice::<Value>(body)? {
            Value::Object(map) => Self::from_map(map),
            Value::Array(_) => Err(invalid("batches are not supported")),
            other => Err(invalid(format!("expected an object, got {other}"))),
        }
    }

    fn from_map(mut map: Map<String, Value>) -> Result<Self, MessageError> {
        match map.remove("jsonrpc") {
            Some(Value::String(v)) if v == "2.0" => {}
            other => return Err(invalid(format!("jsonrpc must be \"2.0\", got {other:?}"))),
        }
        let id = map.remove("id");
        let method = map.remove("method");

        if let Some(method) = method {
            let Value::String(method) = method else {
                return Err(invalid("method must be a string"));
            };
            let params = parse_params(map.remove("params"))?;
            return Ok(match id {
                None => Self::Notification(Notification { method, params }),
                Some(id) => Self::Request(Request {
                    id: parse_id(id)?,
                    method,
                    params,
                }),
            });
        }

        let id = match id {
            None => return Err(invalid("message has neither method nor id")),
            Some(Value::Null) => None,
            Some(id) => Some(parse_id(id)?),
        };
        let result = match (map.remove("result"), map.remove("error")) {
            (Some(result), None) => {
                if id.is_none() {
                    return Err(invalid("successful response needs an id"));
                }
                Ok(result)
            }
            (None, Some(error)) => Err(serde_json::from_value::<ResponseError>(error)?),
            (Some(_), Some(_)) => return Err(invalid("response has both result and error")),
            (None, None) => return Err(invalid("response has neither result nor error")),
        };
        Ok(Self::Response(Response { id, result }))
    }

    /// Encodes the message as a JSON frame body.
    #[must_use]
    pub fn to_vec(&self) -> Vec<u8> {
        match self {
            Self::Request(req) => encode_request(&req.id, &req.method, req.params.as_ref()),
            Self::Notification(note) => encode_notification(&note.method, note.params.as_ref()),
            Self::Response(resp) => encode_response(resp.id.as_ref(), resp.result.as_ref()),
        }
    }
}

#[derive(Serialize)]
struct OutgoingRequest<'a, P: Serialize + ?Sized> {
    jsonrpc: &'static str,
    id: &'a RequestId,
    method: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    params: Option<&'a P>,
}

#[derive(Serialize)]
struct OutgoingNotification<'a, P: Serialize + ?Sized> {
    jsonrpc: &'static str,
    method: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    params: Option<&'a P>,
}

#[derive(Serialize)]
struct OutgoingResponseOk<'a, R: Serialize + ?Sized> {
    jsonrpc: &'static str,
    id: Option<&'a RequestId>,
    result: &'a R,
}

#[derive(Serialize)]
struct OutgoingResponseErr<'a> {
    jsonrpc: &'static str,
    id: Option<&'a RequestId>,
    error: &'a ResponseError,
}

/// Encodes a JSON-RPC 2.0 request directly from borrowed typed parameters.
#[must_use]
pub fn encode_request<P: Serialize + ?Sized>(
    id: &RequestId,
    method: &str,
    params: Option<&P>,
) -> Vec<u8> {
    serde_json::to_vec(&OutgoingRequest {
        jsonrpc: "2.0",
        id,
        method,
        params,
    })
    .unwrap_or_default()
}

/// Encodes a JSON-RPC 2.0 notification directly from borrowed typed parameters.
#[must_use]
pub fn encode_notification<P: Serialize + ?Sized>(method: &str, params: Option<&P>) -> Vec<u8> {
    serde_json::to_vec(&OutgoingNotification {
        jsonrpc: "2.0",
        method,
        params,
    })
    .unwrap_or_default()
}

/// Encodes a JSON-RPC 2.0 response directly from borrowed values.
#[must_use]
pub fn encode_response<R: Serialize + ?Sized>(
    id: Option<&RequestId>,
    result: Result<&R, &ResponseError>,
) -> Vec<u8> {
    match result {
        Ok(result) => serde_json::to_vec(&OutgoingResponseOk {
            jsonrpc: "2.0",
            id,
            result,
        }),
        Err(error) => serde_json::to_vec(&OutgoingResponseErr {
            jsonrpc: "2.0",
            id,
            error,
        }),
    }
    .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn parse(value: &Value) -> Result<Message, MessageError> {
        Message::from_slice(&serde_json::to_vec(&value).unwrap())
    }

    #[test]
    fn decodes_each_kind() {
        assert_eq!(
            parse(&json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"a":1}})).unwrap(),
            Message::request(1, "initialize", Some(json!({"a":1})))
        );
        assert_eq!(
            parse(&json!({"jsonrpc":"2.0","method":"initialized","params":{}})).unwrap(),
            Message::notification("initialized", Some(json!({})))
        );
        assert_eq!(
            parse(&json!({"jsonrpc":"2.0","id":"abc","method":"exit"})).unwrap(),
            Message::request(RequestId::String("abc".into()), "exit", None)
        );
        assert_eq!(
            parse(&json!({"jsonrpc":"2.0","id":2,"result":null})).unwrap(),
            Message::response_ok(RequestId::Number(2), Value::Null)
        );
        assert_eq!(
            parse(&json!({"jsonrpc":"2.0","id":3,"error":{"code":-32801,"message":"modified"}}))
                .unwrap(),
            Message::response_err(
                Some(RequestId::Number(3)),
                ResponseError::new(error_codes::CONTENT_MODIFIED, "modified")
            )
        );
        assert_eq!(
            parse(
                &json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"x","data":[1]}})
            )
            .unwrap(),
            Message::response_err(
                None,
                ResponseError {
                    code: error_codes::PARSE_ERROR,
                    message: "x".into(),
                    data: Some(json!([1])),
                }
            )
        );
    }

    #[test]
    fn round_trips() {
        let messages = [
            Message::request(
                7,
                "textDocument/hover",
                Some(json!({"position":{"line":1}})),
            ),
            Message::request(RequestId::String("s-1".into()), "shutdown", None),
            Message::notification("$/cancelRequest", Some(json!({"id":7}))),
            Message::notification("exit", None),
            Message::response_ok(RequestId::Number(7), json!({"contents":"hi"})),
            Message::response_ok(RequestId::Number(8), Value::Null),
            Message::response_err(
                Some(RequestId::Number(9)),
                ResponseError::new(error_codes::REQUEST_CANCELLED, "cancelled"),
            ),
            Message::response_err(None, ResponseError::new(error_codes::PARSE_ERROR, "bad")),
        ];
        for message in messages {
            let bytes = message.to_vec();
            assert_eq!(
                Message::from_slice(&bytes).unwrap(),
                message,
                "{}",
                String::from_utf8_lossy(&bytes)
            );
        }
    }

    #[test]
    fn encodes_the_jsonrpc_member() {
        let value: Value =
            serde_json::from_slice(&Message::notification("exit", None).to_vec()).unwrap();
        assert_eq!(value, json!({"jsonrpc":"2.0","method":"exit"}));
    }

    #[test]
    fn rejects_invalid_messages() {
        let parse_error = Message::from_slice(b"{not json").unwrap_err();
        assert_eq!(parse_error.code(), error_codes::PARSE_ERROR);

        for bad in [
            json!([{"jsonrpc":"2.0","method":"a"}]),
            json!("hello"),
            json!({"id":1,"method":"a"}),
            json!({"jsonrpc":"1.0","id":1,"method":"a"}),
            json!({"jsonrpc":"2.0","id":1.5,"method":"a"}),
            json!({"jsonrpc":"2.0","id":true,"method":"a"}),
            json!({"jsonrpc":"2.0","method":5}),
            json!({"jsonrpc":"2.0","method":"a","params":3}),
            json!({"jsonrpc":"2.0","id":1}),
            json!({"jsonrpc":"2.0","id":1,"result":1,"error":{"code":1,"message":"x"}}),
            json!({"jsonrpc":"2.0","id":null,"result":1}),
            json!({"jsonrpc":"2.0","result":1}),
            json!({"jsonrpc":"2.0","id":1,"error":{"message":"no code"}}),
        ] {
            let err = parse(&bad).unwrap_err();
            assert!(
                matches!(err, MessageError::Invalid(_) | MessageError::Json(_)),
                "{bad} gave {err:?}"
            );
        }
    }
}
