//! Searching the names a whole project defines (`workspace/symbol`): the `gW`
//! list.

use std::path::PathBuf;
use std::sync::Arc;

use lsp_types::{
    BaseSymbolInformation, Location, PartialResultParams, Position, Request, Uri,
    WorkDoneProgressParams, WorkspaceSymbolLocation, WorkspaceSymbolParams, WorkspaceSymbolRequest,
    WorkspaceSymbolResponse,
};
use ropey::Rope;

use super::client::LspClient;
use super::navigate::{REQUEST_TIMEOUT, on};
use super::places::Texts;
use super::symbols::{Reader, Symbol, one_line};
use super::{PositionEncoding, RequestError};

/// Most symbols one search gives.
pub const MAX_FOUND: usize = 1000;

/// Said when no server of the file can search the project.
const UNSUPPORTED: &str = "No language server searches the project's symbols";

/// A search, asked of the servers of an open file.
#[derive(Clone, Debug)]
pub struct FindRequest {
    /// The open file.
    pub path: PathBuf,
    /// Its text, which may not be saved.
    pub text: Rope,
    /// What to search. The server decides what matches.
    pub query: String,
}

/// A symbol and its file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FoundSymbol {
    /// The file that defines it.
    pub path: PathBuf,
    /// The symbol. It has no depth and no detail.
    pub symbol: Symbol,
}

/// The answer to a [`FindRequest`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FindReply {
    /// Same as [`FindRequest::query`].
    pub query: String,
    /// What was found, in the server's order, or why nothing could be.
    pub found: Result<Vec<FoundSymbol>, String>,
}

/// Asks `clients` one after the other. The first that finds something wins.
pub async fn run(clients: Vec<Arc<LspClient>>, request: FindRequest) -> FindReply {
    let path = std::path::absolute(&request.path).unwrap_or(request.path);
    let own = (path, request.text);
    let query = request.query;
    let mut found = Err(UNSUPPORTED.to_owned());
    for client in clients.iter().filter(|client| supports(client)) {
        let answer = tokio::time::timeout(REQUEST_TIMEOUT, ask(client, &query, &own))
            .await
            .unwrap_or_else(|_| Err(format!("{} timed out", client.name())));
        let done = answer.as_ref().is_ok_and(|found| !found.is_empty());
        // Nothing found says more than a failure.
        if answer.is_ok() || found.is_err() {
            found = answer;
        }
        if done {
            break;
        }
    }
    FindReply { query, found }
}

fn supports(client: &LspClient) -> bool {
    on(client.capabilities().workspace_symbol_provider.as_ref())
        || client.is_registered(WorkspaceSymbolRequest::METHOD.as_str())
}

async fn ask(
    client: &LspClient,
    query: &str,
    own: &(PathBuf, Rope),
) -> Result<Vec<FoundSymbol>, String> {
    let question = || {
        client.request::<WorkspaceSymbolRequest>(WorkspaceSymbolParams {
            query: query.to_owned(),
            work_done_progress_params: WorkDoneProgressParams::default(),
            partial_result_params: PartialResultParams::default(),
        })
    };
    let mut answer = question().await;
    // The server learned more about the project meanwhile.
    if matches!(answer, Err(RequestError::Stale)) {
        answer = question().await;
    }
    let Some(answer) = answer.map_err(|err| err.to_string())? else {
        return Ok(Vec::new());
    };
    let (encoding, own) = (client.position_encoding(), own.clone());
    // Reading files blocks, so it runs off the async thread.
    let found = tokio::task::spawn_blocking(move || convert(answer, encoding, &own));
    found.await.map_err(|err| err.to_string())
}

fn convert(
    answer: WorkspaceSymbolResponse,
    encoding: PositionEncoding,
    own: &(PathBuf, Rope),
) -> Vec<FoundSymbol> {
    let found: Vec<(BaseSymbolInformation, Uri, Position)> = match answer {
        WorkspaceSymbolResponse::SymbolInformationList(list) => list
            .into_iter()
            .map(|s| place(s.base_symbol_information, s.location))
            .collect(),
        WorkspaceSymbolResponse::WorkspaceSymbolList(list) => list
            .into_iter()
            .map(|s| match s.location {
                WorkspaceSymbolLocation::Location(at) => place(s.base_symbol_information, at),
                WorkspaceSymbolLocation::LocationUriOnly(file) => {
                    (s.base_symbol_information, file.uri, Position::new(0, 0))
                }
            })
            .collect(),
    };
    let mut texts = Texts::new(own);
    found
        .into_iter()
        .take(MAX_FOUND)
        .filter_map(|(base, uri, start)| {
            let (path, text) = texts.of(&uri)?;
            let reader = Reader { text, encoding };
            let symbol = reader.symbol(&base.name, base.kind, start)?;
            let container = one_line(&base.container_name.unwrap_or_default());
            Some(FoundSymbol {
                path,
                symbol: Symbol {
                    container,
                    ..symbol
                },
            })
        })
        .collect()
}

fn place(base: BaseSymbolInformation, at: Location) -> (BaseSymbolInformation, Uri, Position) {
    (base, at.uri, at.range.start)
}

#[cfg(test)]
#[path = "project_symbols_tests.rs"]
mod tests;
