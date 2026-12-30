//! Hover and "go to" requests (`K`, definition, declaration, type
//! definition, implementation, references) for the editor.
//!
//! [`run`] asks every server that supports a request, in order, and takes the
//! first answer that has something in it. Locations are converted to rows and
//! byte columns here, off the editor thread, so the editor only has to jump
//! or fill a list.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use lsp_types::{
    Declaration, DeclarationParams, DeclarationRequest, DeclarationResponse, Definition,
    DefinitionParams, DefinitionRequest, DefinitionResponse, HoverParams, HoverRequest,
    ImplementationParams, ImplementationRequest, ImplementationResponse, Location,
    PartialResultParams, Position, ReferenceContext, ReferenceParams, ReferencesRequest, Request,
    SignatureHelpParams, SignatureHelpRequest, TextDocumentIdentifier, TextDocumentPositionParams,
    TypeDefinitionParams, TypeDefinitionRequest, TypeDefinitionResponse, WorkDoneProgressParams,
};
use ropey::Rope;
use ruvi_core::io::MAX_NORMAL_FILE_BYTES;
use ruvi_core::sandbox::read_small;
use ruvi_core::tx::BufferVersion;
use serde::Serialize;

use super::client::LspClient;
use super::fanout::{self, Step};
use super::hover::hover_markdown;
use super::position::{byte_to_position, position_to_byte};
pub use super::signature::SignatureLine;
use super::signature::signature_line;
use super::uri::{path_to_uri, uri_to_path};
use super::{PositionEncoding, RequestError};

/// How long one server may take to answer.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);

/// Most locations one request returns (a reference list can be huge).
pub const MAX_LOCATIONS: usize = 1000;

/// Longest preview kept for a location, in bytes.
const MAX_PREVIEW: usize = 200;

/// What the user asked about the symbol under the cursor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavKind {
    /// `K`: documentation in a float.
    Hover,
    /// `<C-k>` in Insert mode: the signature of the call being typed.
    SignatureHelp,
    /// The same after typing this character, asked only of the servers that
    /// want it then.
    SignatureAfter(char),
    /// `grd`, `gd`.
    Definition,
    /// `grD`.
    Declaration,
    /// `grt`.
    TypeDefinition,
    /// `gri`.
    Implementation,
    /// `grr`: all uses.
    References,
}

impl NavKind {
    /// What the user sees in messages ("No definition found").
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Hover => "hover information",
            Self::SignatureHelp | Self::SignatureAfter(_) => "signature help",
            Self::Definition => "definition",
            Self::Declaration => "declaration",
            Self::TypeDefinition => "type definition",
            Self::Implementation => "implementation",
            Self::References => "references",
        }
    }

    const fn method(self) -> &'static str {
        match self {
            Self::Hover => HoverRequest::METHOD.as_str(),
            Self::SignatureHelp | Self::SignatureAfter(_) => SignatureHelpRequest::METHOD.as_str(),
            Self::Definition => DefinitionRequest::METHOD.as_str(),
            Self::Declaration => DeclarationRequest::METHOD.as_str(),
            Self::TypeDefinition => TypeDefinitionRequest::METHOD.as_str(),
            Self::Implementation => ImplementationRequest::METHOD.as_str(),
            Self::References => ReferencesRequest::METHOD.as_str(),
        }
    }
}

/// A question about the cursor position of an open file.
#[derive(Clone, Debug)]
pub struct NavRequest {
    /// Chosen by the editor; echoed in the [`NavReply`].
    pub id: u64,
    /// What to ask.
    pub kind: NavKind,
    /// The open file.
    pub path: PathBuf,
    /// Buffer version the servers have; answers for other versions are dropped.
    pub version: BufferVersion,
    /// The text of `version`, to convert the byte offset to an LSP position.
    pub text: Rope,
    /// Cursor byte offset in `text`.
    pub byte: usize,
}

/// One place in a file, ready for the quickfix list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NavLocation {
    /// File.
    pub path: PathBuf,
    /// 0-based row.
    pub row: usize,
    /// 0-based byte column in that row.
    pub col: usize,
    /// The line's text, trimmed.
    pub preview: String,
}

/// What came back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NavOutcome {
    /// Hover contents as Markdown.
    Hover(String),
    /// The signature of the call being typed.
    Signature(SignatureLine),
    /// Sorted, de-duplicated locations (never empty).
    Locations(Vec<NavLocation>),
    /// A server answered but had nothing.
    Nothing,
    /// The text moved on, or the server gave up because it learned more about
    /// the project meanwhile. The same question may get an answer now.
    Stale,
    /// No attached server can answer this.
    Unsupported,
    /// The request failed or timed out.
    Failed(String),
}

/// The answer to a [`NavRequest`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NavReply {
    /// Same as [`NavRequest::id`].
    pub id: u64,
    /// What was asked.
    pub kind: NavKind,
    /// The file it was asked about.
    pub path: PathBuf,
    /// The buffer version it was asked about.
    pub version: BufferVersion,
    /// The result.
    pub outcome: NavOutcome,
}

impl NavReply {
    /// A reply saying no server can answer (nothing is attached).
    #[must_use]
    pub fn unsupported(request: &NavRequest) -> Self {
        Self::new(request, NavOutcome::Unsupported)
    }

    fn new(request: &NavRequest, outcome: NavOutcome) -> Self {
        Self {
            id: request.id,
            kind: request.kind,
            path: request.path.clone(),
            version: request.version,
            outcome,
        }
    }
}

/// Whether a capability field (`true`, an options object, `null`/`false`) is on.
fn on<T: Serialize>(capability: Option<&T>) -> bool {
    capability
        .and_then(|c| serde_json::to_value(c).ok())
        .is_some_and(|v| !matches!(v, serde_json::Value::Null | serde_json::Value::Bool(false)))
}

fn supports(client: &LspClient, kind: NavKind) -> bool {
    let caps = client.capabilities();
    let static_on = match kind {
        NavKind::Hover => on(caps.hover_provider.as_ref()),
        NavKind::SignatureHelp => caps.signature_help_provider.is_some(),
        NavKind::SignatureAfter(typed) => {
            let help = caps.signature_help_provider.as_ref();
            let triggers = help.and_then(|help| help.trigger_characters.as_ref());
            return triggers.is_some_and(|all| all.iter().any(|t| t.chars().eq([typed])));
        }
        NavKind::Definition => on(caps.definition_provider.as_ref()),
        NavKind::Declaration => on(caps.declaration_provider.as_ref()),
        NavKind::TypeDefinition => on(caps.type_definition_provider.as_ref()),
        NavKind::Implementation => on(caps.implementation_provider.as_ref()),
        NavKind::References => on(caps.references_provider.as_ref()),
    };
    static_on || client.is_registered(kind.method())
}

/// Asks `clients` (the servers the file is attached to) about `request`.
pub async fn run(clients: Vec<Arc<LspClient>>, request: NavRequest) -> NavReply {
    let request = Arc::new(request);
    let outcome = ask(&clients, &request).await;
    NavReply::new(&request, outcome)
}

async fn ask(clients: &[Arc<LspClient>], request: &Arc<NavRequest>) -> NavOutcome {
    let Some(path) = std::path::absolute(&request.path).ok() else {
        return NavOutcome::Unsupported;
    };
    let Some(uri) = path_to_uri(&path) else {
        return NavOutcome::Unsupported;
    };
    let path = Arc::new(path);
    let eligible: Vec<_> = clients
        .iter()
        .filter(|c| supports(c, request.kind))
        .cloned()
        .collect();
    fanout::first_in_order(
        eligible,
        |client| {
            let uri = uri.clone();
            let path = Arc::clone(&path);
            let request = Arc::clone(request);
            async move {
                let position =
                    byte_to_position(&request.text, request.byte, client.position_encoding());
                let asked = tokio::time::timeout(
                    REQUEST_TIMEOUT,
                    query(&client, &uri, &request, position, &path),
                )
                .await;
                match asked {
                    Ok(Ok(NavOutcome::Nothing)) => Step::Fallback(NavOutcome::Nothing),
                    Ok(Ok(found)) => Step::Ready(found),
                    Ok(Err(RequestError::Stale)) => {
                        Step::stale(&client, &uri, request.version, NavOutcome::Stale)
                    }
                    Ok(Err(err)) => Step::Fallback(NavOutcome::Failed(err.to_string())),
                    Err(_) => {
                        Step::Fallback(NavOutcome::Failed(format!("{} timed out", client.name())))
                    }
                }
            }
        },
        NavOutcome::Unsupported,
        |_acc, fallback| fallback,
    )
    .await
}

async fn query(
    client: &Arc<LspClient>,
    uri: &lsp_types::Uri,
    request: &NavRequest,
    position: Position,
    path: &std::path::Path,
) -> Result<NavOutcome, RequestError> {
    let at = TextDocumentPositionParams::new(TextDocumentIdentifier::new(uri.clone()), position);
    let version = request.version;
    // The four "go to" requests take the same params and answers under
    // different type names.
    macro_rules! goto {
        ($request:ident, $params:ident) => {{
            let params = $params {
                text_document_position_params: at.clone(),
                work_done_progress_params: WorkDoneProgressParams::default(),
                partial_result_params: PartialResultParams::default(),
            };
            let response = client
                .document_request::<$request>(uri, version, params)
                .await?;
            response.map_or_else(Vec::new, Answer::locations)
        }};
    }
    let found = match request.kind {
        NavKind::Hover => {
            let params = HoverParams {
                text_document_position_params: at.clone(),
                work_done_progress_params: WorkDoneProgressParams::default(),
            };
            let hover = client
                .document_request::<HoverRequest>(uri, version, params)
                .await?;
            return Ok(hover
                .and_then(|h| hover_markdown(&h))
                .map_or(NavOutcome::Nothing, NavOutcome::Hover));
        }
        NavKind::SignatureHelp | NavKind::SignatureAfter(_) => {
            let params = SignatureHelpParams {
                context: None,
                text_document_position_params: at.clone(),
                work_done_progress_params: WorkDoneProgressParams::default(),
            };
            let help = client
                .document_request::<SignatureHelpRequest>(uri, version, params)
                .await?;
            return Ok(help
                .and_then(|h| signature_line(&h))
                .map_or(NavOutcome::Nothing, NavOutcome::Signature));
        }
        NavKind::Definition => goto!(DefinitionRequest, DefinitionParams),
        NavKind::Declaration => goto!(DeclarationRequest, DeclarationParams),
        NavKind::TypeDefinition => goto!(TypeDefinitionRequest, TypeDefinitionParams),
        NavKind::Implementation => goto!(ImplementationRequest, ImplementationParams),
        NavKind::References => {
            let params = ReferenceParams {
                text_document_position_params: at.clone(),
                work_done_progress_params: WorkDoneProgressParams::default(),
                partial_result_params: PartialResultParams::default(),
                context: ReferenceContext {
                    include_declaration: true,
                },
            };
            client
                .document_request::<ReferencesRequest>(uri, version, params)
                .await?
                .unwrap_or_default()
        }
    };
    let encoding = client.position_encoding();
    let own = (path.to_path_buf(), request.text.clone());
    // Reading files blocks, so it runs off the async thread.
    let converted = tokio::task::spawn_blocking(move || convert(&found, encoding, &own))
        .await
        .unwrap_or_default();
    Ok(if converted.is_empty() {
        NavOutcome::Nothing
    } else {
        NavOutcome::Locations(converted)
    })
}

/// The answer of a "go to" request. The protocol gives each request its own
/// name for the same shapes: one place, several, or links.
trait Answer {
    fn locations(self) -> Vec<Location>;
}

macro_rules! answer {
    ($response:ident, $places:ident, $links:ident, $of:ident) => {
        impl Answer for $response {
            fn locations(self) -> Vec<Location> {
                match self {
                    Self::$places($of::Location(location)) => vec![location],
                    Self::$places($of::LocationList(locations)) => locations,
                    Self::$links(links) => links
                        .into_iter()
                        .map(|link| Location::new(link.target_uri, link.target_selection_range))
                        .collect(),
                }
            }
        }
    };
}

answer!(
    DefinitionResponse,
    Definition,
    DefinitionLinkList,
    Definition
);
answer!(
    DeclarationResponse,
    Declaration,
    DeclarationLinkList,
    Declaration
);
answer!(
    TypeDefinitionResponse,
    Definition,
    DefinitionLinkList,
    Definition
);
answer!(
    ImplementationResponse,
    Definition,
    DefinitionLinkList,
    Definition
);

/// Rows, byte columns and line previews for `found`. `own` is the file the
/// request came from, with its current text (the disk copy may be older).
fn convert(
    found: &[Location],
    encoding: PositionEncoding,
    own: &(PathBuf, Rope),
) -> Vec<NavLocation> {
    let mut texts: HashMap<PathBuf, Option<Rope>> = HashMap::new();
    texts.insert(own.0.clone(), Some(own.1.clone()));
    let mut out = Vec::new();
    for location in found.iter().take(MAX_LOCATIONS) {
        let Some(path) = uri_to_path(&location.uri) else {
            continue;
        };
        let path = std::path::absolute(&path).unwrap_or(path);
        let text = texts.entry(path.clone()).or_insert_with(|| {
            let text = read_small(&path, MAX_NORMAL_FILE_BYTES).ok()?;
            Some(Rope::from_str(std::str::from_utf8(&text).ok()?))
        });
        let Some(text) = text else { continue };
        let byte = position_to_byte(text, location.range.start, encoding);
        let row = text.byte_to_line(byte);
        let line_start = text.line_to_byte(row);
        let line = text.line(row).to_string();
        out.push(NavLocation {
            path,
            row,
            col: byte - line_start,
            preview: preview(&line),
        });
    }
    out.sort_by(|a, b| (&a.path, a.row, a.col).cmp(&(&b.path, b.row, b.col)));
    out.dedup();
    out
}

fn preview(line: &str) -> String {
    let line = line.trim();
    let mut end = line.len().min(MAX_PREVIEW);
    while !line.is_char_boundary(end) {
        end -= 1;
    }
    line[..end].to_owned()
}

#[cfg(test)]
mod tests {
    use lsp_types::{LocationLink, Range};

    use super::*;

    fn uri(path: &str) -> lsp_types::Uri {
        path_to_uri(std::path::Path::new(path)).unwrap()
    }

    #[test]
    fn every_response_shape_gives_locations() {
        let range = Range::new(Position::new(1, 2), Position::new(1, 5));
        let one = Location::new(uri("/w/a.rs"), range);
        assert_eq!(
            DefinitionResponse::Definition(Definition::Location(one.clone())).locations(),
            vec![one.clone()]
        );
        assert_eq!(
            DeclarationResponse::Declaration(Declaration::LocationList(vec![one.clone()]))
                .locations(),
            vec![one]
        );
        let link = LocationLink {
            origin_selection_range: None,
            target_uri: uri("/w/b.rs"),
            target_range: Range::default(),
            target_selection_range: range,
        };
        assert_eq!(
            DefinitionResponse::DefinitionLinkList(vec![link]).locations(),
            vec![Location::new(uri("/w/b.rs"), range)]
        );
    }

    #[test]
    fn locations_use_the_open_text_and_are_sorted_without_duplicates() {
        let own = (
            PathBuf::from("/w/a.rs"),
            Rope::from_str("fn a() {}\n  let é = a();\n"),
        );
        let at = |line, ch| {
            Location::new(
                uri("/w/a.rs"),
                Range::new(Position::new(line, ch), Position::new(line, ch + 1)),
            )
        };
        // UTF-16 column 7 is after "  let é" (the é is 2 bytes, 1 unit).
        let found = vec![at(1, 7), at(0, 3), at(1, 7), at(9, 0)];
        let out = convert(&found, PositionEncoding::Utf16, &own);
        let spots: Vec<_> = out.iter().map(|l| (l.row, l.col)).collect();
        assert_eq!(spots, vec![(0, 3), (1, 8), (2, 0)]);
        assert_eq!(out[1].preview, "let é = a();");
    }

    #[test]
    fn capability_flags_are_read_from_bools_and_objects() {
        assert!(!on::<bool>(None));
        assert!(!on(Some(&false)));
        assert!(on(Some(&true)));
        assert!(on(Some(&serde_json::json!({"workDoneProgress": true}))));
    }
}
