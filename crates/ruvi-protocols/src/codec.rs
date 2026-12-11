//! Shared `Content-Length` byte framing.
//!
//! LSP over stdio, DAP over TCP (`codelldb --port`) and Ruvi's JSON-RPC
//! control socket all frame each message the same way:
//!
//! ```text
//! Content-Length: 52\r\n
//! \r\n
//! {"jsonrpc":"2.0","id":1,"method":"initialize",...}
//! ```
//!
//! [`FrameReader`] and [`FrameWriter`] move whole frames over any
//! `AsyncRead` / `AsyncWrite` half. They know nothing about JSON: the body is
//! returned as raw bytes and decoded by [`crate::jsonrpc`] (or the DAP schema).
//!
//! The reader is strict about what it needs and lenient about the rest:
//! `Content-Length` is required, header names are case-insensitive, unknown
//! headers (including `Content-Type`) are ignored, and a bare `\n` line ending
//! is accepted alongside `\r\n` because some servers emit it. A framing error
//! leaves the stream out of sync, so callers should drop the connection.

use thiserror::Error;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};

/// Largest body accepted by default (64 MiB). Big enough for the largest
/// real-world responses (full-workspace symbol lists, semantic tokens of huge
/// files) while stopping a broken peer from making Ruvi allocate unboundedly.
pub const DEFAULT_MAX_FRAME_LEN: usize = 64 * 1024 * 1024;

/// Longest single header line accepted, in bytes.
pub const MAX_HEADER_LINE_LEN: usize = 8 * 1024;

/// Most header lines accepted in one frame.
pub const MAX_HEADER_LINES: usize = 32;

/// Errors produced while reading or writing frames.
#[derive(Debug, Error)]
pub enum CodecError {
    /// The underlying reader or writer failed.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    /// The peer closed the stream in the middle of a frame.
    #[error("stream ended in the middle of a frame")]
    UnexpectedEof,
    /// The header block ended without a `Content-Length` header.
    #[error("frame has no Content-Length header")]
    MissingContentLength,
    /// A header line could not be parsed.
    #[error("invalid frame header: {0}")]
    InvalidHeader(String),
    /// The announced body is larger than the reader's limit.
    #[error("frame body of {len} bytes exceeds the {max} byte limit")]
    FrameTooLarge {
        /// Announced body length.
        len: usize,
        /// Configured limit.
        max: usize,
    },
}

/// Reads `Content-Length` framed messages from an async byte stream.
#[derive(Debug)]
pub struct FrameReader<R> {
    inner: BufReader<R>,
    max_frame_len: usize,
    line: Vec<u8>,
}

impl<R: AsyncRead + Unpin> FrameReader<R> {
    /// Wraps `reader` with the [`DEFAULT_MAX_FRAME_LEN`] body limit.
    pub fn new(reader: R) -> Self {
        Self::with_max_frame_len(reader, DEFAULT_MAX_FRAME_LEN)
    }

    /// Wraps `reader`, rejecting bodies larger than `max_frame_len` bytes.
    pub fn with_max_frame_len(reader: R, max_frame_len: usize) -> Self {
        Self {
            inner: BufReader::new(reader),
            max_frame_len,
            line: Vec::with_capacity(64),
        }
    }

    /// Returns the configured body limit.
    #[must_use]
    pub const fn max_frame_len(&self) -> usize {
        self.max_frame_len
    }

    /// Reads the next frame body.
    ///
    /// Returns `Ok(None)` when the peer closes the stream cleanly between
    /// frames, and [`CodecError::UnexpectedEof`] when it closes mid-frame.
    ///
    /// # Errors
    ///
    /// Returns a [`CodecError`] on I/O failure, a malformed or missing
    /// `Content-Length` header, or a body above the configured limit.
    pub async fn read_frame(&mut self) -> Result<Option<Vec<u8>>, CodecError> {
        let mut content_length: Option<usize> = None;
        let mut header_lines = 0usize;
        let mut first = true;

        loop {
            self.line.clear();
            let read = (&mut self.inner)
                .take(MAX_HEADER_LINE_LEN as u64 + 1)
                .read_until(b'\n', &mut self.line)
                .await?;
            if read == 0 {
                return if first {
                    Ok(None)
                } else {
                    Err(CodecError::UnexpectedEof)
                };
            }
            first = false;

            let Some(without_lf) = self.line.strip_suffix(b"\n") else {
                return if self.line.len() > MAX_HEADER_LINE_LEN {
                    Err(CodecError::InvalidHeader(format!(
                        "header line longer than {MAX_HEADER_LINE_LEN} bytes"
                    )))
                } else {
                    Err(CodecError::UnexpectedEof)
                };
            };
            let text = without_lf.strip_suffix(b"\r").unwrap_or(without_lf);
            if text.is_empty() {
                break;
            }

            header_lines += 1;
            if header_lines > MAX_HEADER_LINES {
                return Err(CodecError::InvalidHeader(format!(
                    "more than {MAX_HEADER_LINES} header lines"
                )));
            }

            let text = std::str::from_utf8(text)
                .map_err(|_| CodecError::InvalidHeader("header is not valid UTF-8".into()))?;
            let (name, value) = text
                .split_once(':')
                .ok_or_else(|| CodecError::InvalidHeader(format!("missing ':' in {text:?}")))?;
            if name.trim().eq_ignore_ascii_case("content-length") {
                let len: usize = value.trim().parse().map_err(|_| {
                    CodecError::InvalidHeader(format!("bad Content-Length {:?}", value.trim()))
                })?;
                if content_length.is_some_and(|prev| prev != len) {
                    return Err(CodecError::InvalidHeader(
                        "conflicting Content-Length headers".into(),
                    ));
                }
                content_length = Some(len);
            }
        }

        let len = content_length.ok_or(CodecError::MissingContentLength)?;
        if len > self.max_frame_len {
            return Err(CodecError::FrameTooLarge {
                len,
                max: self.max_frame_len,
            });
        }
        let mut body = vec![0; len];
        match self.inner.read_exact(&mut body).await {
            Ok(_) => Ok(Some(body)),
            Err(err) if err.kind() == std::io::ErrorKind::UnexpectedEof => {
                Err(CodecError::UnexpectedEof)
            }
            Err(err) => Err(err.into()),
        }
    }

    /// Returns the wrapped reader, dropping any buffered bytes.
    pub fn into_inner(self) -> R {
        self.inner.into_inner()
    }
}

/// Writes `Content-Length` framed messages to an async byte stream.
#[derive(Debug)]
pub struct FrameWriter<W> {
    inner: W,
    buf: Vec<u8>,
}

impl<W: AsyncWrite + Unpin> FrameWriter<W> {
    /// Wraps `writer`.
    pub fn new(writer: W) -> Self {
        Self {
            inner: writer,
            buf: Vec::new(),
        }
    }

    /// Writes one frame (header and body in a single write) and flushes it.
    ///
    /// # Errors
    ///
    /// Returns [`CodecError::Io`] if the write or flush fails.
    pub async fn write_frame(&mut self, body: &[u8]) -> Result<(), CodecError> {
        self.buf.clear();
        encode_frame_into(body, &mut self.buf);
        self.inner.write_all(&self.buf).await?;
        self.inner.flush().await?;
        Ok(())
    }

    /// Returns the wrapped writer.
    pub fn into_inner(self) -> W {
        self.inner
    }
}

/// Appends the framed form of `body` (header followed by body) to `out`.
pub fn encode_frame_into(body: &[u8], out: &mut Vec<u8>) {
    out.reserve(body.len() + 32);
    out.extend_from_slice(b"Content-Length: ");
    out.extend_from_slice(body.len().to_string().as_bytes());
    out.extend_from_slice(b"\r\n\r\n");
    out.extend_from_slice(body);
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn read_all(bytes: &[u8]) -> Vec<Result<Option<Vec<u8>>, String>> {
        let mut reader = FrameReader::new(bytes);
        let mut out = Vec::new();
        loop {
            match reader.read_frame().await {
                Ok(Some(body)) => out.push(Ok(Some(body))),
                Ok(None) => {
                    out.push(Ok(None));
                    break;
                }
                Err(err) => {
                    out.push(Err(err.to_string()));
                    break;
                }
            }
        }
        out
    }

    #[tokio::test]
    async fn reads_back_to_back_frames() {
        let mut bytes = Vec::new();
        encode_frame_into(b"{\"a\":1}", &mut bytes);
        encode_frame_into(b"", &mut bytes);
        encode_frame_into("{\"é\":\"ü\"}".as_bytes(), &mut bytes);
        let frames = read_all(&bytes).await;
        assert_eq!(
            frames,
            vec![
                Ok(Some(b"{\"a\":1}".to_vec())),
                Ok(Some(Vec::new())),
                Ok(Some("{\"é\":\"ü\"}".as_bytes().to_vec())),
                Ok(None),
            ]
        );
    }

    #[tokio::test]
    async fn header_names_are_case_insensitive_and_extra_headers_ignored() {
        let bytes = b"content-type: application/vscode-jsonrpc; charset=utf-8\r\n\
                      CONTENT-LENGTH:   2 \r\n\r\n{}";
        assert_eq!(
            read_all(bytes).await,
            vec![Ok(Some(b"{}".to_vec())), Ok(None)]
        );
    }

    #[tokio::test]
    async fn accepts_bare_newlines() {
        let bytes = b"Content-Length: 2\n\n{}";
        assert_eq!(
            read_all(bytes).await,
            vec![Ok(Some(b"{}".to_vec())), Ok(None)]
        );
    }

    #[tokio::test]
    async fn eof_mid_frame_is_an_error() {
        for bytes in [
            &b"Content-Length: 10\r\n"[..],
            b"Content-Length: 10\r\n\r\n{}",
            b"Content-Len",
        ] {
            let mut reader = FrameReader::new(bytes);
            assert!(
                matches!(reader.read_frame().await, Err(CodecError::UnexpectedEof)),
                "{bytes:?}"
            );
        }
    }

    type Case = (&'static [u8], fn(&CodecError) -> bool);

    #[tokio::test]
    async fn rejects_bad_headers() {
        let cases: [Case; 5] = [
            (b"Content-Type: x\r\n\r\n{}", |e| {
                matches!(e, CodecError::MissingContentLength)
            }),
            (b"Content-Length: -1\r\n\r\n", |e| {
                matches!(e, CodecError::InvalidHeader(_))
            }),
            (b"no colon here\r\n\r\n", |e| {
                matches!(e, CodecError::InvalidHeader(_))
            }),
            (b"Content-Length: 2\r\nContent-Length: 3\r\n\r\n{}", |e| {
                matches!(e, CodecError::InvalidHeader(_))
            }),
            (b"Content-Length: \xff\r\n\r\n", |e| {
                matches!(e, CodecError::InvalidHeader(_))
            }),
        ];
        for (bytes, expected) in cases {
            let err = FrameReader::new(bytes).read_frame().await.unwrap_err();
            assert!(expected(&err), "{bytes:?} gave {err:?}");
        }
    }

    #[tokio::test]
    async fn enforces_limits() {
        let mut reader = FrameReader::with_max_frame_len(&b"Content-Length: 11\r\n\r\n"[..], 10);
        assert!(matches!(
            reader.read_frame().await,
            Err(CodecError::FrameTooLarge { len: 11, max: 10 })
        ));

        let long = format!("X-Pad: {}\r\n", "a".repeat(MAX_HEADER_LINE_LEN));
        let err = FrameReader::new(long.as_bytes())
            .read_frame()
            .await
            .unwrap_err();
        assert!(matches!(err, CodecError::InvalidHeader(_)), "{err:?}");

        let many = "X-Pad: a\r\n".repeat(MAX_HEADER_LINES + 1);
        let err = FrameReader::new(many.as_bytes())
            .read_frame()
            .await
            .unwrap_err();
        assert!(matches!(err, CodecError::InvalidHeader(_)), "{err:?}");
    }

    #[tokio::test]
    async fn round_trips_over_a_duplex_pipe_in_small_chunks() {
        let (client, server) = tokio::io::duplex(7);
        let bodies: Vec<Vec<u8>> = (0..50)
            .map(|i| format!("{{\"id\":{i},\"pad\":\"{}\"}}", "x".repeat(i * 13)).into_bytes())
            .collect();
        let expected = bodies.clone();
        let writer = tokio::spawn(async move {
            let mut writer = FrameWriter::new(client);
            for body in &bodies {
                writer.write_frame(body).await.unwrap();
            }
        });
        let mut reader = FrameReader::new(server);
        for body in &expected {
            assert_eq!(reader.read_frame().await.unwrap().as_ref(), Some(body));
        }
        writer.await.unwrap();
        assert_eq!(reader.read_frame().await.unwrap(), None);
    }
}
