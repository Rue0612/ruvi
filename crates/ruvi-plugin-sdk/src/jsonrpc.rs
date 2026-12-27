//! Pure-`std` newline-delimited JSON-RPC 2.0 framing and envelope helpers.
//!
//! Provides bounded `\n`-delimited frame reading without allocating more than
//! `max_bytes + 2` bytes, compact line writing, and canonical JSON-RPC 2.0
//! request, notification, response, and error envelope constructors.

use std::io::{self, BufRead, Read, Write};

use serde_json::{Value, json};

pub use crate::protocol::{
    INTERNAL_ERROR, INVALID_PARAMS, INVALID_REQUEST, METHOD_NOT_FOUND, PARSE_ERROR,
};

/// JSON-RPC protocol version string.
pub const JSONRPC_VERSION: &str = "2.0";

/// Outcome of reading a single bounded newline-delimited frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoundedLine<T> {
    /// A complete line (or the final bytes before EOF) whose payload does not
    /// exceed `max_bytes`.
    Line(T),
    /// The reader reached EOF before any bytes arrived.
    Eof,
    /// The line's payload (excluding a trailing `\n`) exceeded `max_bytes`.
    TooLong,
}

/// Reads one newline-delimited frame into `buf` without buffering more than
/// `max_bytes + 2` bytes.
///
/// Clears `buf` on entry so callers can reuse a single allocation across reads.
/// The payload length check excludes a single trailing `\n` byte, while `buf`
/// preserves the raw bytes (including any trailing `\n`) for verbatim
/// forwarding.
pub fn read_bounded_bytes<'a>(
    reader: &mut impl BufRead,
    buf: &'a mut Vec<u8>,
    max_bytes: usize,
) -> io::Result<BoundedLine<&'a [u8]>> {
    buf.clear();
    // One extra byte for a trailing `\n`, plus one more to detect an oversized
    // payload without buffering unbounded input.
    let cap = u64::try_from(max_bytes)
        .unwrap_or(u64::MAX)
        .saturating_add(2);
    let read = reader.by_ref().take(cap).read_until(b'\n', buf)?;
    if read == 0 {
        return Ok(BoundedLine::Eof);
    }
    let payload = buf.strip_suffix(b"\n").unwrap_or(buf);
    if payload.len() > max_bytes {
        return Ok(BoundedLine::TooLong);
    }
    Ok(BoundedLine::Line(buf.as_slice()))
}

/// Reads one newline-delimited UTF-8 line without buffering more than
/// `max_bytes + 2` bytes.
///
/// Strips a single trailing `\n` byte if present and returns an
/// [`io::ErrorKind::InvalidData`] error when the line is not valid UTF-8.
pub fn read_bounded_line(
    reader: &mut impl BufRead,
    max_bytes: usize,
) -> io::Result<BoundedLine<String>> {
    let mut raw = Vec::new();
    match read_bounded_bytes(reader, &mut raw, max_bytes)? {
        BoundedLine::Eof => return Ok(BoundedLine::Eof),
        BoundedLine::TooLong => return Ok(BoundedLine::TooLong),
        BoundedLine::Line(_) => {}
    }
    if raw.last() == Some(&b'\n') {
        raw.pop();
    }
    let text =
        String::from_utf8(raw).map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
    Ok(BoundedLine::Line(text))
}

/// Serializes one JSON value as a single compact line terminated by `\n` and
/// flushes `writer`.
pub fn write_line<W: Write>(writer: &mut W, message: &Value) -> io::Result<()> {
    let mut bytes = serde_json::to_vec(message).map_err(io::Error::other)?;
    bytes.push(b'\n');
    writer.write_all(&bytes)?;
    writer.flush()
}

/// Builds a JSON-RPC 2.0 request envelope.
#[must_use]
pub fn request(id: &Value, method: &str, params: &Value) -> Value {
    json!({
        "jsonrpc": JSONRPC_VERSION,
        "id": id,
        "method": method,
        "params": params,
    })
}

/// Builds a JSON-RPC 2.0 notification envelope (no `id`).
#[must_use]
pub fn notification(method: &str, params: &Value) -> Value {
    json!({
        "jsonrpc": JSONRPC_VERSION,
        "method": method,
        "params": params,
    })
}

/// Builds a successful JSON-RPC 2.0 response envelope.
#[must_use]
pub fn response(id: &Value, result: &Value) -> Value {
    json!({
        "jsonrpc": JSONRPC_VERSION,
        "id": id,
        "result": result,
    })
}

/// Builds a JSON-RPC 2.0 error response envelope.
#[must_use]
pub fn error_response(id: &Value, code: i64, message: &str) -> Value {
    json!({
        "jsonrpc": JSONRPC_VERSION,
        "id": id,
        "error": { "code": code, "message": message },
    })
}

/// Builds a JSON-RPC 2.0 response envelope from a `Result<Value, (i64, String)>`.
#[must_use]
pub fn result_response(id: &Value, outcome: Result<Value, (i64, String)>) -> Value {
    match outcome {
        Ok(result) => response(id, &result),
        Err((code, message)) => error_response(id, code, &message),
    }
}

#[cfg(test)]
#[path = "jsonrpc_tests.rs"]
mod tests;
