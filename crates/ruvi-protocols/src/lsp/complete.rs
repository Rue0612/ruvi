//! The `textDocument/completion` request the editor sends while typing.
//!
//! [`run`] asks the first attached server that offers completion and turns
//! its answer into menu entries (see [`completion`](super::completion)). The
//! menu is filtered by the editor as the user keeps typing, so the server is
//! asked again only when the list is incomplete or a new word starts.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use lsp_types::CompletionRequest as Completion;
use lsp_types::{
    CompletionContext, CompletionParams, CompletionTriggerKind, PartialResultParams,
    TextDocumentIdentifier, TextDocumentPositionParams, WorkDoneProgressParams,
};
use ropey::Rope;
use ruvi_core::tx::BufferVersion;

use super::client::LspClient;
use super::completion::{CompletionEntry, entries};
use super::fanout::{self, Step};
use super::position::byte_to_position;
use super::uri::path_to_uri;
use super::{PositionEncoding, RequestError};

/// How long one server may take to answer. Completion is typed against, so
/// an answer later than this is of no use.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(2);

/// Most entries kept from one answer (a server may list thousands).
pub const MAX_ENTRIES: usize = 2000;

/// A question about the cursor position of an open file.
#[derive(Clone, Debug)]
pub struct CompletionRequest {
    /// Chosen by the editor; echoed in the [`CompletionReply`].
    pub id: u64,
    /// The open file.
    pub path: PathBuf,
    /// Buffer version the servers have; answers for other versions are dropped.
    pub version: BufferVersion,
    /// The text of `version`, to convert the byte offset to an LSP position.
    pub text: Rope,
    /// Cursor byte offset in `text`.
    pub byte: usize,
    /// The character that triggered the request (`.`), if it was one.
    pub trigger: Option<char>,
}

/// What came back.
#[derive(Clone, Debug, PartialEq)]
pub enum CompletionOutcome {
    /// The menu entries in the server's order.
    Items {
        /// The entries, at most [`MAX_ENTRIES`].
        entries: Vec<CompletionEntry>,
        /// Ask again as the user keeps typing.
        incomplete: bool,
        /// How the server counts columns, needed to accept an entry.
        encoding: PositionEncoding,
        /// The server to ask for the rest of an entry, when it takes that
        /// question (see [`resolve`](super::resolve)).
        resolver: Option<String>,
    },
    /// A server answered but had nothing.
    Nothing,
    /// No attached server offers completion.
    Unsupported,
    /// The request failed or timed out.
    Failed(String),
}

/// The answer to a [`CompletionRequest`].
#[derive(Clone, Debug, PartialEq)]
pub struct CompletionReply {
    /// Same as [`CompletionRequest::id`].
    pub id: u64,
    /// The file it was asked about.
    pub path: PathBuf,
    /// The buffer version it was asked about.
    pub version: BufferVersion,
    /// The result.
    pub outcome: CompletionOutcome,
}

impl CompletionReply {
    /// A reply saying no server can answer (nothing is attached).
    #[must_use]
    pub fn unsupported(request: &CompletionRequest) -> Self {
        Self::new(request, CompletionOutcome::Unsupported)
    }

    fn new(request: &CompletionRequest, outcome: CompletionOutcome) -> Self {
        Self {
            id: request.id,
            path: request.path.clone(),
            version: request.version,
            outcome,
        }
    }
}

/// The name of `client`, when it answers `completionItem/resolve`.
fn resolver(client: &LspClient) -> Option<String> {
    let offer = client.capabilities().completion_provider.as_ref()?;
    (offer.resolve_provider == Some(true)).then(|| client.name().to_owned())
}

/// Asks `clients` (the servers the file is attached to) about `request`.
pub async fn run(clients: Vec<Arc<LspClient>>, request: CompletionRequest) -> CompletionReply {
    let outcome = ask(&clients, &request).await;
    CompletionReply::new(&request, outcome)
}

async fn ask(clients: &[Arc<LspClient>], request: &CompletionRequest) -> CompletionOutcome {
    let Some(uri) = std::path::absolute(&request.path)
        .ok()
        .and_then(|path| path_to_uri(&path))
    else {
        return CompletionOutcome::Unsupported;
    };
    let eligible: Vec<_> = clients
        .iter()
        .filter(|c| c.capabilities().completion_provider.is_some())
        .cloned()
        .collect();
    fanout::first_in_order(
        eligible,
        |client| {
            let uri = uri.clone();
            let version = request.version;
            let encoding = client.position_encoding();
            let position = byte_to_position(&request.text, request.byte, encoding);
            let params = CompletionParams {
                text_document_position_params: TextDocumentPositionParams::new(
                    TextDocumentIdentifier::new(uri.clone()),
                    position,
                ),
                work_done_progress_params: WorkDoneProgressParams::default(),
                partial_result_params: PartialResultParams::default(),
                context: Some(CompletionContext {
                    trigger_kind: if request.trigger.is_some() {
                        CompletionTriggerKind::TriggerCharacter
                    } else {
                        CompletionTriggerKind::Invoked
                    },
                    trigger_character: request.trigger.map(String::from),
                }),
            };
            async move {
                let asked = tokio::time::timeout(
                    REQUEST_TIMEOUT,
                    client.document_request::<Completion>(&uri, version, params),
                )
                .await;
                match asked {
                    Ok(Ok(Some(response))) => {
                        let (mut found, incomplete) = entries(response);
                        found.truncate(MAX_ENTRIES);
                        if !found.is_empty() {
                            return Step::Ready(CompletionOutcome::Items {
                                entries: found,
                                incomplete,
                                encoding,
                                resolver: resolver(&client),
                            });
                        }
                        Step::Fallback(CompletionOutcome::Nothing)
                    }
                    Ok(Ok(None)) => Step::Fallback(CompletionOutcome::Nothing),
                    Ok(Err(RequestError::Stale)) => {
                        Step::stale(&client, &uri, version, CompletionOutcome::Nothing)
                    }
                    Ok(Err(err)) => Step::Fallback(CompletionOutcome::Failed(err.to_string())),
                    Err(_) => Step::Fallback(CompletionOutcome::Failed(format!(
                        "{} timed out",
                        client.name()
                    ))),
                }
            }
        },
        CompletionOutcome::Unsupported,
        |_acc, fallback| fallback,
    )
    .await
}
