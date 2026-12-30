//! The part of a completion entry the server works out only when asked
//! (`completionItem/resolve`): the edits elsewhere in the file, such as the
//! import a name needs.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use lsp_types::{CompletionItem, CompletionResolveRequest, TextEdit};
use ropey::Rope;
use ruvi_core::tx::BufferVersion;

use super::client::LspClient;
use super::complete::{self, CompletionOutcome, CompletionRequest};
use super::uri::path_to_uri;

/// How long a server may take. The user has chosen the entry and waits for it.
pub const RESOLVE_TIMEOUT: Duration = Duration::from_millis(500);

/// Why there is no import when [`RESOLVE_TIMEOUT`] ran out.
pub const TOO_SLOW: &str = "the language server took too long";

/// A question about the entry the user accepts.
#[derive(Clone, Debug)]
pub struct ResolveRequest {
    /// Chosen by the editor; echoed in the [`ResolveReply`].
    pub id: u64,
    /// The open file.
    pub path: PathBuf,
    /// Buffer version the servers have.
    pub version: BufferVersion,
    /// The text of `version`.
    pub text: Rope,
    /// Cursor byte offset in `text`.
    pub byte: usize,
    /// The server that offered the entry.
    pub server: String,
    /// The entry.
    pub item: CompletionItem,
    /// The entry is from a list made for an older text. Servers may give
    /// nothing for those, so the list is asked for again first.
    pub outdated: bool,
}

/// The answer to a [`ResolveRequest`].
#[derive(Clone, Debug, PartialEq)]
pub struct ResolveReply {
    /// Same as [`ResolveRequest::id`].
    pub id: u64,
    /// The edits that go with the entry, for the text of the request, or why
    /// there are none.
    pub edits: Result<Vec<TextEdit>, String>,
}

/// Whether `item` has something left to ask its server for.
#[must_use]
pub const fn is_unresolved(item: &CompletionItem) -> bool {
    item.additional_text_edits.is_none() && item.data.is_some()
}

/// Asks the server of the entry among `clients` about `request`.
pub async fn run(clients: Vec<Arc<LspClient>>, request: ResolveRequest) -> ResolveReply {
    let id = request.id;
    let edits = tokio::time::timeout(RESOLVE_TIMEOUT, ask(clients, request))
        .await
        .unwrap_or_else(|_| Err(TOO_SLOW.to_owned()));
    ResolveReply { id, edits }
}

async fn ask(
    clients: Vec<Arc<LspClient>>,
    request: ResolveRequest,
) -> Result<Vec<TextEdit>, String> {
    let client = clients
        .into_iter()
        .find(|client| client.name() == request.server)
        .ok_or("the language server stopped")?;
    let uri = std::path::absolute(&request.path)
        .ok()
        .and_then(|path| path_to_uri(&path))
        .ok_or("the file has no address")?;
    let version = request.version;
    let mut item = if request.outdated {
        renewed(&client, request).await?
    } else {
        request.item
    };
    if is_unresolved(&item) {
        item = client
            .document_request::<CompletionResolveRequest>(&uri, version, item)
            .await
            .map_err(|err| err.to_string())?;
    }
    Ok(item.additional_text_edits.unwrap_or_default())
}

/// The same entry in the list for the text of `request`.
async fn renewed(
    client: &Arc<LspClient>,
    request: ResolveRequest,
) -> Result<CompletionItem, String> {
    let question = CompletionRequest {
        id: request.id,
        path: request.path,
        version: request.version,
        text: request.text,
        byte: request.byte,
        trigger: None,
    };
    let reply = complete::run(vec![Arc::clone(client)], question).await;
    let entries = match reply.outcome {
        CompletionOutcome::Items { entries, .. } => entries,
        CompletionOutcome::Failed(why) => return Err(why),
        CompletionOutcome::Nothing | CompletionOutcome::Unsupported => Vec::new(),
    };
    let old = &request.item;
    entries
        .into_iter()
        .map(|entry| entry.item)
        .find(|new| {
            new.label == old.label
                && new.kind == old.kind
                && new.label_details == old.label_details
                && new.detail == old.detail
        })
        .ok_or_else(|| "the language server no longer offers it".to_owned())
}
