//! Async `Content-Length` framing of JSON-RPC messages over `tokio::io`.

use std::io;

use ::tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use serde_json::Value;

use crate::framing::{HeaderParser, LineAction, encode_frame};
pub use crate::framing::{MAX_HEADER_LINE_LEN, MAX_HEADER_LINES, MAX_MESSAGE_LEN};

/// Reads one message. Answers `None` at end of input before a header starts.
pub async fn read_message<R: AsyncBufRead + Unpin>(reader: &mut R) -> io::Result<Option<Value>> {
    let Some(length) = read_content_length(reader).await? else {
        return Ok(None);
    };
    let mut body = vec![0; length];
    reader.read_exact(&mut body).await?;
    serde_json::from_slice(&body)
        .map(Some)
        .map_err(io::Error::from)
}

/// Reads the header block of one message and returns its validated
/// `Content-Length`, or `None` at end of input before any header bytes arrive.
async fn read_content_length<R: AsyncBufRead + Unpin>(reader: &mut R) -> io::Result<Option<usize>> {
    let mut parser = HeaderParser::default();
    let mut buf = Vec::new();
    loop {
        buf.clear();
        let read = (&mut *reader)
            .take(MAX_HEADER_LINE_LEN as u64 + 1)
            .read_until(b'\n', &mut buf)
            .await?;
        if read == 0 {
            return parser.on_eof();
        }
        if let LineAction::EndOfHeaders(length) = parser.feed_line(&buf)? {
            return Ok(Some(length));
        }
    }
}

/// Writes one message, header and body in one call.
pub async fn write_message<W: AsyncWrite + Unpin>(
    writer: &mut W,
    message: &Value,
) -> io::Result<()> {
    let frame = encode_frame(message)?;
    writer.write_all(&frame).await?;
    writer.flush().await
}

#[cfg(test)]
#[path = "framing_tests.rs"]
mod tests;
