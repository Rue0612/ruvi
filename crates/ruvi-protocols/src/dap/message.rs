//! The JSON messages of the Debug Adapter Protocol.
//!
//! DAP shares its framing with LSP but is not JSON-RPC: every message has a
//! `seq` and a `type`, a response names its request in `request_seq`, and an
//! error is a `success: false` with text for the user.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// Something that happened in the debugger (`stopped`, `output`, ...).
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Event {
    /// Event name, e.g. `stopped`.
    #[serde(rename = "event")]
    pub name: String,
    /// Event details; `null` when it has none.
    #[serde(default)]
    pub body: Value,
}

/// The answer to one of our requests.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Response {
    /// The `seq` of the request it answers.
    pub request_seq: i64,
    /// Whether the request worked. An answer that doesn't say so did not.
    #[serde(default)]
    pub success: bool,
    /// Short reason of a failure.
    #[serde(default)]
    pub message: Option<String>,
    /// The result, or the details of a failure.
    #[serde(default)]
    pub body: Value,
}

/// A request from the adapter to Ruvi (`runInTerminal`, `startDebugging`).
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct ReverseRequest {
    /// What the answer must name in `request_seq`.
    pub seq: i64,
    /// Command name.
    pub command: String,
}

/// Any message an adapter sends.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Message {
    /// See [`Event`].
    Event(Event),
    /// See [`Response`].
    Response(Response),
    /// See [`ReverseRequest`].
    Request(ReverseRequest),
}

impl Response {
    /// The text of a failure: the adapter's full sentence when there is one,
    /// else its short reason.
    #[must_use]
    pub fn error_text(&self) -> String {
        let detail = self.body.get("error");
        detail
            .and_then(|error| error.get("format"))
            .and_then(Value::as_str)
            .map(|format| {
                let variables = detail.and_then(|error| error.get("variables"));
                fill_placeholders(format, variables.and_then(Value::as_object))
            })
            .or_else(|| self.message.clone())
            .unwrap_or_else(|| "the debugger gave no reason".to_owned())
    }
}

/// Replaces each `{name}` in `format` by its variable. Unknown names stay, and
/// a value is never searched for more placeholders.
fn fill_placeholders(format: &str, variables: Option<&Map<String, Value>>) -> String {
    let mut out = String::with_capacity(format.len());
    let mut rest = format;
    while let Some(open) = rest.find('{') {
        let (before, from_open) = rest.split_at(open);
        out.push_str(before);
        let value = from_open.find('}').and_then(|close| {
            let value = variables?.get(&from_open[1..close])?.as_str()?;
            Some((value, close))
        });
        if let Some((value, close)) = value {
            out.push_str(value);
            rest = &from_open[close + 1..];
        } else {
            out.push('{');
            rest = &from_open[1..];
        }
    }
    out.push_str(rest);
    out
}

#[derive(Serialize)]
struct OutgoingRequest<'a, P: ?Sized> {
    seq: i64,
    r#type: &'static str,
    command: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    arguments: Option<&'a P>,
}

#[derive(Serialize)]
struct OutgoingRefusal<'a> {
    seq: i64,
    r#type: &'static str,
    request_seq: i64,
    success: bool,
    command: &'a str,
    message: &'a str,
}

/// Encodes a request.
///
/// # Errors
///
/// If `arguments` has no JSON form.
pub fn encode_request<P: Serialize + ?Sized>(
    seq: i64,
    command: &str,
    arguments: Option<&P>,
) -> serde_json::Result<Vec<u8>> {
    serde_json::to_vec(&OutgoingRequest {
        seq,
        r#type: "request",
        command,
        arguments,
    })
}

/// Encodes a "no" to a request from the adapter.
///
/// # Errors
///
/// None in practice: every field has a JSON form.
pub fn encode_refusal(
    seq: i64,
    request: &ReverseRequest,
    message: &str,
) -> serde_json::Result<Vec<u8>> {
    serde_json::to_vec(&OutgoingRefusal {
        seq,
        r#type: "response",
        request_seq: request.seq,
        success: false,
        command: &request.command,
        message,
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn parse(value: Value) -> serde_json::Result<Message> {
        serde_json::from_value(value)
    }

    fn failure(value: Value) -> String {
        match parse(value).unwrap() {
            Message::Response(response) => {
                assert!(!response.success);
                response.error_text()
            }
            other => panic!("not a response: {other:?}"),
        }
    }

    #[test]
    fn reads_each_kind_of_message() {
        assert_eq!(
            parse(json!({"seq": 1, "type": "event", "event": "initialized"})).unwrap(),
            Message::Event(Event {
                name: "initialized".into(),
                body: Value::Null,
            })
        );
        assert_eq!(
            parse(json!({
                "seq": 2, "type": "response", "request_seq": 7, "success": true,
                "command": "threads", "body": {"threads": []}
            }))
            .unwrap(),
            Message::Response(Response {
                request_seq: 7,
                success: true,
                message: None,
                body: json!({"threads": []}),
            })
        );
        assert_eq!(
            parse(json!({
                "seq": 3, "type": "request", "command": "runInTerminal",
                "arguments": {"args": ["sh"]}
            }))
            .unwrap(),
            Message::Request(ReverseRequest {
                seq: 3,
                command: "runInTerminal".into(),
            })
        );
        assert!(parse(json!({"seq": 4, "type": "surprise"})).is_err());
        assert!(parse(json!({"jsonrpc": "2.0", "id": 1, "method": "a"})).is_err());
    }

    #[test]
    fn a_response_without_success_is_a_failure() {
        assert_eq!(
            failure(json!({"type": "response", "request_seq": 1})),
            "the debugger gave no reason"
        );
    }

    #[test]
    fn a_failure_prefers_the_full_sentence() {
        assert_eq!(
            failure(json!({
                "type": "response", "request_seq": 1, "success": false,
                "message": "Internal debugger error"
            })),
            "Internal debugger error"
        );
        assert_eq!(
            failure(json!({
                "type": "response", "request_seq": 1, "success": false, "message": "short",
                "body": {"error": {
                    "id": 1, "format": "{file}: {why} {other} {",
                    "variables": {"file": "{why}", "why": "não existe"}
                }}
            })),
            "{why}: não existe {other} {"
        );
    }

    #[test]
    fn writes_requests_and_refusals() {
        let request = encode_request(1, "next", Some(&json!({"threadId": 5}))).unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&request).unwrap(),
            json!({"seq": 1, "type": "request", "command": "next", "arguments": {"threadId": 5}})
        );
        let bare = encode_request::<()>(2, "configurationDone", None).unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&bare).unwrap(),
            json!({"seq": 2, "type": "request", "command": "configurationDone"})
        );
        let asked = ReverseRequest {
            seq: 9,
            command: "runInTerminal".into(),
        };
        assert_eq!(
            serde_json::from_slice::<Value>(&encode_refusal(3, &asked, "no").unwrap()).unwrap(),
            json!({
                "seq": 3, "type": "response", "request_seq": 9, "success": false,
                "command": "runInTerminal", "message": "no"
            })
        );
    }
}
