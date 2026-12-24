//! `Content-Length` framing of JSON-RPC messages, the same as LSP, used on a
//! plugin's stdin and stdout.

use std::io::{self, BufRead, Read, Write};

use serde_json::Value;

/// Largest message accepted, in bytes; Ruvi's `plugin_host.max_message_len`
/// default.
pub const MAX_MESSAGE_LEN: usize = 8 * 1024 * 1024;
/// Longest single header line accepted, in bytes.
pub const MAX_HEADER_LINE_LEN: usize = 8 * 1024;
/// Most header lines accepted in one message.
pub const MAX_HEADER_LINES: usize = 32;

const CONTENT_LENGTH: &str = "content-length";

/// Outcome of feeding one raw header line into [`HeaderParser`].
pub(crate) enum LineAction {
    Continue,
    EndOfHeaders(usize),
}

/// Shared strict `Content-Length` header parser used by both sync and async
/// readers.
#[derive(Default)]
pub(crate) struct HeaderParser {
    length: Option<usize>,
    header_lines: usize,
    saw_any_line: bool,
}

impl HeaderParser {
    /// Handles EOF before a blank header terminator was seen.
    pub(crate) fn on_eof(&self) -> io::Result<Option<usize>> {
        if self.saw_any_line {
            Err(invalid("input ended inside a header"))
        } else {
            Ok(None)
        }
    }

    /// Validates and incorporates one raw line read up to `\n`.
    pub(crate) fn feed_line(&mut self, buf: &[u8]) -> io::Result<LineAction> {
        self.saw_any_line = true;
        if buf.len() > MAX_HEADER_LINE_LEN {
            return Err(invalid("header line larger than the limit"));
        }
        let Some(without_lf) = buf.strip_suffix(b"\n") else {
            return Err(invalid("input ended inside a header"));
        };
        let header = without_lf.strip_suffix(b"\r").unwrap_or(without_lf);
        if header.is_empty() {
            let Some(length) = self.length else {
                return Err(invalid("missing Content-Length"));
            };
            if length > MAX_MESSAGE_LEN {
                return Err(invalid("message larger than the limit"));
            }
            return Ok(LineAction::EndOfHeaders(length));
        }
        self.header_lines += 1;
        if self.header_lines > MAX_HEADER_LINES {
            return Err(invalid("too many header lines"));
        }
        let header =
            std::str::from_utf8(header).map_err(|_| invalid("header is not valid UTF-8"))?;
        let Some((name, value)) = header.split_once(':') else {
            return Err(invalid("malformed header"));
        };
        if name.trim_ascii().eq_ignore_ascii_case(CONTENT_LENGTH) {
            if self.length.is_some() {
                return Err(invalid("duplicate Content-Length header"));
            }
            self.length = Some(parse_content_length(value)?);
        }
        Ok(LineAction::Continue)
    }
}

/// Parses a `Content-Length` header value as strict ASCII decimal digits.
fn parse_content_length(raw: &str) -> io::Result<usize> {
    let value = raw.trim_ascii();
    if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
        return Err(invalid("bad Content-Length"));
    }
    value
        .parse::<usize>()
        .map_err(|_| invalid("bad Content-Length"))
}

/// Encodes one JSON message with its `Content-Length` header into a single
/// byte buffer.
pub(crate) fn encode_frame(message: &Value) -> io::Result<Vec<u8>> {
    let body = serde_json::to_vec(message)?;
    let mut frame = format!("Content-Length: {}\r\n\r\n", body.len()).into_bytes();
    frame.extend_from_slice(&body);
    Ok(frame)
}

/// Reads one message. Answers `None` at end of input before a header starts.
pub fn read_message<R: BufRead>(reader: &mut R) -> io::Result<Option<Value>> {
    let Some(length) = read_content_length(reader)? else {
        return Ok(None);
    };
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;
    serde_json::from_slice(&body)
        .map(Some)
        .map_err(io::Error::from)
}

/// Reads the header block of one message and returns its validated
/// `Content-Length`, or `None` at end of input before any header bytes arrive.
fn read_content_length<R: BufRead>(reader: &mut R) -> io::Result<Option<usize>> {
    let mut parser = HeaderParser::default();
    let mut buf = Vec::new();
    loop {
        buf.clear();
        let read = reader
            .by_ref()
            .take(MAX_HEADER_LINE_LEN as u64 + 1)
            .read_until(b'\n', &mut buf)?;
        if read == 0 {
            return parser.on_eof();
        }
        if let LineAction::EndOfHeaders(length) = parser.feed_line(&buf)? {
            return Ok(Some(length));
        }
    }
}

/// Writes one message, header and body in one call.
pub fn write_message<W: Write>(writer: &mut W, message: &Value) -> io::Result<()> {
    let frame = encode_frame(message)?;
    writer.write_all(&frame)?;
    writer.flush()
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

#[cfg(test)]
#[path = "framing_tests.rs"]
mod tests;
