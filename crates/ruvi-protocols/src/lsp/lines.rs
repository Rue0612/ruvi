//! Questions about a range of lines of an open file, as the ones about inlay
//! hints and the colors of names.

use std::future::Future;
use std::ops::Range as StdRange;
use std::path::PathBuf;
use std::sync::Arc;

use lsp_types::{Position, Range, Uri};
use ropey::Rope;
use ruvi_core::tx::BufferVersion;

use super::client::LspClient;
use super::fanout::{self, Step};
use super::navigate::REQUEST_TIMEOUT;
use super::position::byte_to_position;
use super::uri::path_to_uri;
use super::{PositionEncoding, RequestError};

/// Asks about a line range in an open file.
#[derive(Clone, Debug)]
pub struct LinesRequest {
    /// The open file.
    pub path: PathBuf,
    /// Buffer version the servers have.
    pub version: BufferVersion,
    /// The text of `version`.
    pub text: Rope,
    /// Half-open 0-based line range (`start_line..end_line`) to query.
    pub lines: StdRange<usize>,
}

/// Asks every one of `clients` with `ask`; the first server with anything to
/// say wins. `None` when no server answered.
pub(super) async fn first_answer<T, Fut>(
    clients: Vec<Arc<LspClient>>,
    request: &Arc<LinesRequest>,
    ask: impl Fn(Arc<LspClient>, Uri, Arc<LinesRequest>) -> Fut,
) -> Option<Vec<T>>
where
    T: Send + 'static,
    Fut: Future<Output = Result<Vec<T>, RequestError>> + Send + 'static,
{
    let path = std::path::absolute(&request.path).ok()?;
    let uri = path_to_uri(&path)?;
    fanout::first_in_order(
        clients,
        |client| {
            let (uri, version) = (uri.clone(), request.version);
            let asked = ask(Arc::clone(&client), uri.clone(), Arc::clone(request));
            async move {
                match tokio::time::timeout(REQUEST_TIMEOUT, asked).await {
                    Ok(Ok(found)) if !found.is_empty() => Step::Ready(Some(found)),
                    Ok(Ok(_)) => Step::Fallback(Some(Vec::new())),
                    Ok(Err(RequestError::Stale)) => Step::stale(&client, &uri, version, None),
                    Ok(Err(_)) | Err(_) => Step::Fallback(None),
                }
            }
        },
        None,
        Option::or,
    )
    .await
}

pub(super) fn clamp_lines(text: &Rope, lines: &StdRange<usize>) -> StdRange<usize> {
    let len_lines = text.len_lines();
    let start = lines.start.min(len_lines.saturating_sub(1));
    let end = lines.end.min(len_lines).max(start);
    start..end
}

pub(super) fn byte_range_for_lines(text: &Rope, lines: &StdRange<usize>) -> StdRange<usize> {
    let len_lines = text.len_lines();
    if len_lines == 0 || text.len_bytes() == 0 {
        return 0..0;
    }
    let clamped = clamp_lines(text, lines);
    let start = text.line_to_byte(clamped.start);
    let end = if clamped.end <= clamped.start {
        start
    } else if clamped.end < len_lines {
        text.line_to_byte(clamped.end)
    } else {
        text.len_bytes()
    };
    start..end
}

pub(super) fn line_range(
    text: &Rope,
    lines: &StdRange<usize>,
    encoding: PositionEncoding,
) -> Range {
    let len_lines = text.len_lines();
    if len_lines == 0 || text.len_bytes() == 0 {
        return Range::new(Position::new(0, 0), Position::new(0, 0));
    }
    let clamped = clamp_lines(text, lines);
    let start_byte = text.line_to_byte(clamped.start);
    let start = byte_to_position(text, start_byte, encoding);
    if clamped.end <= clamped.start {
        return Range::new(start, start);
    }
    let end_byte = if clamped.end < len_lines {
        text.line_to_byte(clamped.end).saturating_sub(1)
    } else {
        text.len_bytes()
    };
    let end = byte_to_position(text, end_byte, encoding);
    Range::new(start, end)
}
