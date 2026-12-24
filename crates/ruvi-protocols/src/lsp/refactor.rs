//! Rename (`grn`) and code actions (`gra`).
//!
//! [`run`] asks the servers a file is attached to and answers with a
//! [`RefactorOutcome`]: a list of code actions to choose from, or an
//! [`EditPlan`] (the text edits of a `WorkspaceEdit`, grouped per file) for
//! the editor to apply. The plan keeps LSP edits and the document versions
//! the servers saw, so the editor resolves them against the text it owns and
//! refuses a plan whose files changed in the meantime.
//!
//! Resource operations (create, rename or delete a file) are not supported:
//! a `WorkspaceEdit` that holds one is refused as a whole, so a refactor is
//! never applied half way. The client does not offer `workspace/applyEdit`,
//! so servers put their edits in the answer.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use lsp_types::request::{
    CodeActionRequest, CodeActionResolveRequest, ExecuteCommand, Rename, Request,
};
use lsp_types::{
    CodeAction, CodeActionContext, CodeActionOrCommand, CodeActionParams, Command, Diagnostic,
    ExecuteCommandParams, PartialResultParams, Position, Range, RenameParams,
    TextDocumentIdentifier, TextDocumentPositionParams, TextEdit, WorkDoneProgressParams,
    WorkspaceEdit,
};
use ropey::Rope;
use ruvi_core::tx::BufferVersion;
use serde::Serialize;

use super::client::LspClient;
use super::fanout::{self, Step};
use super::format::{self, FormatSettings};
use super::position::byte_to_position;
use super::uri::path_to_uri;
use super::{PositionEncoding, RequestError};

/// How long one server may take to answer.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

/// Most code actions kept from the servers.
pub const MAX_ACTIONS: usize = 50;

/// What to do at the cursor (or selection).
#[derive(Clone, Debug)]
pub enum RefactorOp {
    /// Rename the symbol under the cursor.
    Rename(String),
    /// List the code actions for the bytes `byte..end`.
    ListActions {
        /// End of the selection in the request text (`byte` when none).
        end: usize,
    },
    /// Run the action the user chose from a [`RefactorOutcome::Actions`] list.
    RunAction(Box<ActionItem>),
    /// Format the whole file.
    Format(FormatSettings),
}

/// A question or order about one open file.
#[derive(Clone, Debug)]
pub struct RefactorRequest {
    /// Chosen by the editor; echoed in the [`RefactorReply`].
    pub id: u64,
    /// The open file.
    pub path: PathBuf,
    /// Buffer version the servers have; answers for other versions are dropped.
    pub version: BufferVersion,
    /// The text of `version`.
    pub text: Rope,
    /// Cursor (or selection start) byte offset in `text`.
    pub byte: usize,
    /// What to do.
    pub op: RefactorOp,
    /// Diagnostics the servers published for the file, newest per server.
    pub diagnostics: Vec<(String, Vec<Diagnostic>)>,
    /// The buffer versions the servers have, per open file.
    pub versions: HashMap<PathBuf, BufferVersion>,
}

/// One entry of the code action list.
#[derive(Clone, Debug, PartialEq)]
pub struct ActionItem {
    /// Name of the server that offered it.
    pub server: String,
    /// What the user reads.
    pub title: String,
    /// The `CodeAction` or `Command` to run.
    pub action: CodeActionOrCommand,
}

/// The text edits of one file.
#[derive(Clone, Debug, PartialEq)]
pub struct FileEdits {
    /// The file.
    pub path: PathBuf,
    /// Edits, all in the coordinates of the text the servers saw.
    pub edits: Vec<TextEdit>,
}

/// Edits to apply to several files, all or none.
#[derive(Clone, Debug, PartialEq)]
pub struct EditPlan {
    /// Files in path order.
    pub files: Vec<FileEdits>,
    /// How the columns of the edits count.
    pub encoding: PositionEncoding,
    /// Buffer versions the servers had for the open files in `files`; the
    /// editor applies the plan only if each open buffer is still at its version.
    pub versions: BTreeMap<PathBuf, BufferVersion>,
}

/// What came back.
#[derive(Clone, Debug, PartialEq)]
pub enum RefactorOutcome {
    /// Code actions to choose from (never empty).
    Actions(Vec<ActionItem>),
    /// Edits to apply.
    Edit(EditPlan),
    /// A server command ran and made no edit.
    Done(String),
    /// A server answered but had nothing (no symbol, no action).
    Nothing,
    /// No attached server can do this.
    Unsupported,
    /// The request failed, timed out or sent something unusable.
    Failed(String),
}

/// The answer to a [`RefactorRequest`].
#[derive(Clone, Debug, PartialEq)]
pub struct RefactorReply {
    /// Same as [`RefactorRequest::id`].
    pub id: u64,
    /// The file it was about.
    pub path: PathBuf,
    /// The buffer version it was about.
    pub version: BufferVersion,
    /// The result.
    pub outcome: RefactorOutcome,
}

impl RefactorReply {
    /// A reply saying no server can answer (nothing is attached).
    #[must_use]
    pub fn unsupported(request: &RefactorRequest) -> Self {
        Self::new(request, RefactorOutcome::Unsupported)
    }

    fn new(request: &RefactorRequest, outcome: RefactorOutcome) -> Self {
        Self {
            id: request.id,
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

fn supports_rename(client: &LspClient) -> bool {
    on(client.capabilities().rename_provider.as_ref()) || client.is_registered(Rename::METHOD)
}

fn supports_actions(client: &LspClient) -> bool {
    on(client.capabilities().code_action_provider.as_ref())
        || client.is_registered(CodeActionRequest::METHOD)
}

/// Does what `request` says with `clients` (the servers the file is attached to).
pub async fn run(clients: Vec<Arc<LspClient>>, request: RefactorRequest) -> RefactorReply {
    let request = Arc::new(request);
    let outcome = ask(&clients, &request).await;
    RefactorReply::new(&request, outcome)
}

async fn ask(clients: &[Arc<LspClient>], request: &Arc<RefactorRequest>) -> RefactorOutcome {
    let Some(path) = std::path::absolute(&request.path).ok() else {
        return RefactorOutcome::Unsupported;
    };
    let Some(uri) = path_to_uri(&path) else {
        return RefactorOutcome::Unsupported;
    };
    match &request.op {
        RefactorOp::RunAction(item) => {
            let Some(client) = clients.iter().find(|c| c.name() == item.server) else {
                return RefactorOutcome::Failed(format!("{} is not running", item.server));
            };
            bounded(client, run_action(client, &uri, request, item)).await
        }
        RefactorOp::ListActions { end } => {
            let end = *end;
            let eligible: Vec<_> = clients
                .iter()
                .filter(|c| supports_actions(c))
                .cloned()
                .collect();
            let outcomes = fanout::collect_ordered(eligible, |client| {
                let uri = uri.clone();
                let request = Arc::clone(request);
                async move { bounded(&client, list_actions(&client, &uri, &request, end)).await }
            })
            .await;
            let mut outcome = RefactorOutcome::Unsupported;
            let mut actions = Vec::new();
            for step in outcomes {
                match step {
                    RefactorOutcome::Actions(found) => actions.extend(found),
                    other => outcome = fold_fallback(outcome, other),
                }
            }
            if actions.is_empty() {
                return outcome;
            }
            actions.truncate(MAX_ACTIONS);
            RefactorOutcome::Actions(actions)
        }
        RefactorOp::Rename(name) => {
            let eligible: Vec<_> = clients
                .iter()
                .filter(|c| supports_rename(c))
                .cloned()
                .collect();
            fanout::first_in_order(
                eligible,
                |client| {
                    let uri = uri.clone();
                    let request = Arc::clone(request);
                    let name = name.clone();
                    async move {
                        bounded_step(&client, rename(&client, &uri, &request, &name)).await
                    }
                },
                RefactorOutcome::Unsupported,
                fold_fallback,
            )
            .await
        }
        RefactorOp::Format(settings) => {
            let settings = *settings;
            let path = Arc::new(path);
            let eligible: Vec<_> = clients
                .iter()
                .filter(|c| format::supports(c))
                .cloned()
                .collect();
            fanout::first_in_order(
                eligible,
                |client| {
                    let uri = uri.clone();
                    let path = Arc::clone(&path);
                    let request = Arc::clone(request);
                    async move {
                        format::run_one_step(&client, &uri, &path, &request, settings)
                            .await
                            .unwrap_or(Step::Fallback(RefactorOutcome::Unsupported))
                    }
                },
                RefactorOutcome::Unsupported,
                fold_fallback,
            )
            .await
        }
    }
}

fn fold_fallback(acc: RefactorOutcome, step: RefactorOutcome) -> RefactorOutcome {
    match step {
        RefactorOutcome::Nothing => RefactorOutcome::Nothing,
        RefactorOutcome::Failed(why) if matches!(acc, RefactorOutcome::Unsupported) => {
            RefactorOutcome::Failed(why)
        }
        _ => acc,
    }
}

/// Waits for `work` at most [`REQUEST_TIMEOUT`].
async fn bounded<F>(client: &LspClient, work: F) -> RefactorOutcome
where
    F: std::future::Future<Output = Result<RefactorOutcome, RequestError>>,
{
    match bounded_step(client, work).await {
        Step::Ready(out) | Step::Fallback(out) | Step::Abort(out) => out,
    }
}

async fn bounded_step<F>(client: &LspClient, work: F) -> Step<RefactorOutcome, RefactorOutcome>
where
    F: std::future::Future<Output = Result<RefactorOutcome, RequestError>>,
{
    match tokio::time::timeout(REQUEST_TIMEOUT, work).await {
        Ok(Ok(RefactorOutcome::Nothing)) => Step::Fallback(RefactorOutcome::Nothing),
        Ok(Ok(RefactorOutcome::Failed(why))) => Step::Fallback(RefactorOutcome::Failed(why)),
        Ok(Ok(found)) => Step::Ready(found),
        // The text moved on while the server worked; the editor drops stale
        // answers anyway.
        Ok(Err(RequestError::Stale)) => Step::Abort(RefactorOutcome::Nothing),
        Ok(Err(err)) => {
            Step::Fallback(RefactorOutcome::Failed(format!("{}: {err}", client.name())))
        }
        Err(_) => Step::Fallback(RefactorOutcome::Failed(format!(
            "{} timed out",
            client.name()
        ))),
    }
}

async fn rename(
    client: &Arc<LspClient>,
    uri: &lsp_types::Uri,
    request: &RefactorRequest,
    new_name: &str,
) -> Result<RefactorOutcome, RequestError> {
    let position = byte_to_position(&request.text, request.byte, client.position_encoding());
    let params = RenameParams {
        text_document_position: TextDocumentPositionParams::new(
            TextDocumentIdentifier::new(uri.clone()),
            position,
        ),
        new_name: new_name.to_owned(),
        work_done_progress_params: WorkDoneProgressParams::default(),
    };
    let edit = client
        .document_request::<Rename>(uri, request.version, params)
        .await?;
    Ok(plan_outcome(edit, client, request))
}

async fn list_actions(
    client: &Arc<LspClient>,
    uri: &lsp_types::Uri,
    request: &RefactorRequest,
    end: usize,
) -> Result<RefactorOutcome, RequestError> {
    let encoding = client.position_encoding();
    let start = byte_to_position(&request.text, request.byte, encoding);
    let stop = byte_to_position(&request.text, end.max(request.byte), encoding);
    let range = Range::new(start, stop);
    let diagnostics = request
        .diagnostics
        .iter()
        .filter(|(server, _)| server == client.name())
        .flat_map(|(_, items)| items)
        .filter(|d| touches(d.range, range))
        .cloned()
        .collect();
    let params = CodeActionParams {
        text_document: TextDocumentIdentifier::new(uri.clone()),
        range,
        context: CodeActionContext {
            diagnostics,
            only: None,
            trigger_kind: Some(lsp_types::CodeActionTriggerKind::INVOKED),
        },
        work_done_progress_params: WorkDoneProgressParams::default(),
        partial_result_params: PartialResultParams::default(),
    };
    let found = client
        .document_request::<CodeActionRequest>(uri, request.version, params)
        .await?
        .unwrap_or_default();
    let items: Vec<ActionItem> = found
        .into_iter()
        .filter(|a| !is_disabled(a))
        .map(|action| ActionItem {
            server: client.name().to_owned(),
            title: title_of(&action).to_owned(),
            action,
        })
        .collect();
    Ok(if items.is_empty() {
        RefactorOutcome::Nothing
    } else {
        RefactorOutcome::Actions(items)
    })
}

/// Whether two ranges share a position (a diagnostic at the cursor counts).
fn touches(a: Range, b: Range) -> bool {
    let key = |p: Position| (p.line, p.character);
    key(a.start) <= key(b.end) && key(b.start) <= key(a.end)
}

fn is_disabled(action: &CodeActionOrCommand) -> bool {
    matches!(action, CodeActionOrCommand::CodeAction(a) if a.disabled.is_some())
}

/// The title the user reads for `action`.
#[must_use]
pub fn title_of(action: &CodeActionOrCommand) -> &str {
    match action {
        CodeActionOrCommand::Command(c) => &c.title,
        CodeActionOrCommand::CodeAction(a) => &a.title,
    }
}

async fn run_action(
    client: &Arc<LspClient>,
    uri: &lsp_types::Uri,
    request: &RefactorRequest,
    item: &ActionItem,
) -> Result<RefactorOutcome, RequestError> {
    let (edit, command) = match &item.action {
        CodeActionOrCommand::Command(command) => (None, Some(command.clone())),
        CodeActionOrCommand::CodeAction(action) => {
            let action = resolve(client, uri, request, action).await?;
            (action.edit, action.command)
        }
    };
    if let Some(edit) = edit {
        // A command that goes with an edit would run before the edit is
        // applied, and could not see its result: the edit wins.
        return Ok(plan_outcome(Some(edit), client, request));
    }
    match command {
        Some(command) => execute(client, command).await,
        None => Ok(RefactorOutcome::Nothing),
    }
}

/// Fills in a lazily computed edit (`codeAction/resolve`), when the server has one.
async fn resolve(
    client: &Arc<LspClient>,
    uri: &lsp_types::Uri,
    request: &RefactorRequest,
    action: &CodeAction,
) -> Result<CodeAction, RequestError> {
    let can_resolve = action.edit.is_none()
        && action.data.is_some()
        && client
            .capabilities()
            .code_action_provider
            .as_ref()
            .is_some_and(|p| {
                matches!(p, lsp_types::CodeActionProviderCapability::Options(o)
                    if o.resolve_provider == Some(true))
            });
    if !can_resolve {
        return Ok(action.clone());
    }
    client
        .document_request::<CodeActionResolveRequest>(uri, request.version, action.clone())
        .await
}

async fn execute(
    client: &Arc<LspClient>,
    command: Command,
) -> Result<RefactorOutcome, RequestError> {
    let params = ExecuteCommandParams {
        command: command.command,
        arguments: command.arguments.unwrap_or_default(),
        work_done_progress_params: WorkDoneProgressParams::default(),
    };
    client.request::<ExecuteCommand>(params).await?;
    Ok(RefactorOutcome::Done(command.title))
}

fn plan_outcome(
    edit: Option<WorkspaceEdit>,
    client: &LspClient,
    request: &RefactorRequest,
) -> RefactorOutcome {
    let Some(edit) = edit else {
        return RefactorOutcome::Nothing;
    };
    match plan_of(edit, client.position_encoding(), &request.versions) {
        Ok(plan) if plan.files.is_empty() => RefactorOutcome::Nothing,
        Ok(plan) => RefactorOutcome::Edit(plan),
        Err(why) => RefactorOutcome::Failed(why),
    }
}

#[path = "refactor_plan.rs"]
mod plan;
pub use plan::plan_of;

#[cfg(test)]
#[path = "refactor_tests.rs"]
mod tests;
