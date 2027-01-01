//! `textDocument/semanticTokens` for a line range of an open file: what each
//! name is, so that the editor colors a module as a module.
//!
//! Only names count. The grammar already tells words of the language, texts,
//! numbers and comments apart, and finer than servers do.

use std::borrow::Cow;
use std::ops::Range as StdRange;
use std::path::PathBuf;
use std::sync::Arc;

use lsp_types::{
    ClientSemanticTokensRequestOptions, PartialResultParams, SemanticToken,
    SemanticTokensClientCapabilities, SemanticTokensOptions, SemanticTokensOptionsRange,
    SemanticTokensParams, SemanticTokensProvider, SemanticTokensRangeParams,
    SemanticTokensRangeRequest, SemanticTokensRequest, TextDocumentIdentifier, TokenFormat, Uri,
    WorkDoneProgressParams,
};
use ropey::Rope;
use ruvi_core::highlight::HighlightGroup;
use ruvi_core::server_colors::ColorSpan;
use ruvi_core::tx::BufferVersion;

use super::client::LspClient;
use super::lines::{self, LinesRequest, byte_range_for_lines, clamp_lines, line_range};
use super::{PositionEncoding, RequestError};

/// The kinds of name that get a color: the protocol's own, and those that
/// rust-analyzer and clangd add.
const KINDS: [(&str, HighlightGroup); 23] = [
    ("namespace", HighlightGroup::Module),
    ("type", HighlightGroup::Type),
    ("class", HighlightGroup::Type),
    ("enum", HighlightGroup::Type),
    ("interface", HighlightGroup::Type),
    ("struct", HighlightGroup::Type),
    ("typeParameter", HighlightGroup::Type),
    ("parameter", HighlightGroup::Parameter),
    ("variable", HighlightGroup::Variable),
    ("property", HighlightGroup::Property),
    ("enumMember", HighlightGroup::EnumVariant),
    ("function", HighlightGroup::Function),
    ("method", HighlightGroup::Function),
    ("macro", HighlightGroup::Macro),
    ("builtinType", HighlightGroup::TypeBuiltin),
    ("concept", HighlightGroup::Type),
    ("const", HighlightGroup::Constant),
    ("constParameter", HighlightGroup::Constant),
    ("generic", HighlightGroup::Type),
    ("procMacro", HighlightGroup::Macro),
    ("static", HighlightGroup::Constant),
    ("typeAlias", HighlightGroup::Type),
    ("union", HighlightGroup::Type),
];

/// The answer to a question about the names in some lines.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ColorsReply {
    /// The file.
    pub path: PathBuf,
    /// The buffer version the positions are in.
    pub version: BufferVersion,
    /// The bytes of `version`'s text that the question was about.
    pub byte_range: StdRange<usize>,
    /// The names, or `None` when no server answered (keep what is shown).
    pub names: Option<Vec<ColorSpan>>,
}

/// What Ruvi tells servers it supports.
pub(super) fn capabilities() -> SemanticTokensClientCapabilities {
    SemanticTokensClientCapabilities {
        dynamic_registration: Some(false),
        requests: ClientSemanticTokensRequestOptions {
            range: Some(true.into()),
            full: Some(true.into()),
        },
        token_types: KINDS.iter().map(|(kind, _)| (*kind).to_owned()).collect(),
        token_modifiers: Vec::new(),
        formats: vec![TokenFormat::Relative],
        overlapping_token_support: Some(false),
        multiline_token_support: Some(false),
        server_cancel_support: Some(false),
        // The grammar colors the rest, so servers can leave it out.
        augments_syntax_tokens: Some(true),
    }
}

/// Asks `clients` what the names are; the first server with any wins.
pub async fn run(clients: Vec<Arc<LspClient>>, request: LinesRequest) -> ColorsReply {
    let request = Arc::new(request);
    let eligible = clients
        .into_iter()
        .filter(|c| options(c).is_some())
        .collect();
    let names = lines::first_answer(eligible, &request, ask).await;
    let lines = clamp_lines(&request.text, &request.lines);
    ColorsReply {
        path: request.path.clone(),
        version: request.version,
        byte_range: byte_range_for_lines(&request.text, &lines),
        names,
    }
}

async fn ask(
    client: Arc<LspClient>,
    uri: Uri,
    request: Arc<LinesRequest>,
) -> Result<Vec<ColorSpan>, RequestError> {
    let Some(options) = options(&client) else {
        return Ok(Vec::new());
    };
    let encoding = client.position_encoding();
    let text_document = TextDocumentIdentifier::new(uri.clone());
    let by_range = (options.range.as_ref())
        .is_some_and(|range| !matches!(range, SemanticTokensOptionsRange::Bool(false)));
    let found = if by_range {
        let params = SemanticTokensRangeParams {
            text_document,
            range: line_range(&request.text, &request.lines, encoding),
            work_done_progress_params: WorkDoneProgressParams::default(),
            partial_result_params: PartialResultParams::default(),
        };
        client
            .document_request::<SemanticTokensRangeRequest>(&uri, request.version, params)
            .await?
    } else {
        // Such a server answers about the whole file, and `convert` keeps
        // the lines that were asked about.
        let params = SemanticTokensParams {
            text_document,
            work_done_progress_params: WorkDoneProgressParams::default(),
            partial_result_params: PartialResultParams::default(),
        };
        client
            .document_request::<SemanticTokensRequest>(&uri, request.version, params)
            .await?
    };
    Ok(convert(
        &found.unwrap_or_default().data,
        &options.legend.token_types,
        &request,
        encoding,
    ))
}

fn options(client: &LspClient) -> Option<&SemanticTokensOptions> {
    match client.capabilities().semantic_tokens_provider.as_ref()? {
        SemanticTokensProvider::SemanticTokensOptions(options) => Some(options),
        SemanticTokensProvider::SemanticTokensRegistrationOptions(registered) => {
            Some(&registered.semantic_tokens_options)
        }
    }
}

/// The names among `tokens` in the lines asked about. Each token says where it
/// starts from the one before it, so one pass over each line finds them all.
fn convert(
    tokens: &[SemanticToken],
    legend: &[String],
    request: &LinesRequest,
    encoding: PositionEncoding,
) -> Vec<ColorSpan> {
    let groups: Vec<Option<HighlightGroup>> = legend.iter().map(|kind| group(kind)).collect();
    let lines = clamp_lines(&request.text, &request.lines);
    let mut line = 0usize;
    let mut content: Option<(Cow<'_, str>, usize)> = None;
    let mut at = 0usize;
    let mut names = Vec::new();
    for token in tokens {
        if token.delta_line > 0 {
            line = line.saturating_add(token.delta_line as usize);
            content = None;
            at = 0;
        }
        if line >= lines.end {
            break;
        }
        if line < lines.start {
            continue;
        }
        let (text, start) = content.get_or_insert_with(|| line_text(&request.text, line));
        at += encoding.byte_from_character(&text[at..], token.delta_start);
        let len = encoding.byte_from_character(&text[at..], token.length);
        let group = groups.get(token.token_type as usize).copied().flatten();
        if let Some(group) = group.filter(|_| len > 0) {
            names.push(ColorSpan {
                bytes: *start + at..*start + at + len,
                group,
            });
        }
    }
    names
}

fn line_text(text: &Rope, line: usize) -> (Cow<'_, str>, usize) {
    let content: Cow<'_, str> = text.line(line).into();
    let len = content.trim_end_matches(['\n', '\r']).len();
    let content = match content {
        Cow::Borrowed(content) => Cow::Borrowed(&content[..len]),
        Cow::Owned(mut content) => {
            content.truncate(len);
            Cow::Owned(content)
        }
    };
    (content, text.line_to_byte(line))
}

fn group(kind: &str) -> Option<HighlightGroup> {
    let &(_, group) = KINDS.iter().find(|(name, _)| *name == kind)?;
    Some(group)
}

#[cfg(test)]
#[path = "name_colors_tests.rs"]
mod tests;
