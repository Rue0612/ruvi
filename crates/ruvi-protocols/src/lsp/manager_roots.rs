//! Workspace root discovery, routine server responses, and concurrent
//! shutdown helpers for [`super::manager::LspManager`].

use std::path::{Path, PathBuf};
use std::sync::Arc;

use ruvi_core::sandbox::read_small;
use serde_json::Value;
use tokio::task::{AbortHandle, JoinSet};

use super::client::{LspClient, StartError};
use super::mailbox::IncomingReceiver;
use super::manager::{ServerDefinition, ServerKey};
use crate::jsonrpc::{Request, ResponseError, error_codes};

/// Non-blocking attach result used by the background sync loop.
#[derive(Debug)]
pub(super) enum AttachState {
    /// Already running for this file.
    Attached(ServerKey, Arc<LspClient>),
    /// Startup is in flight in a background task (new or deduplicated).
    Starting(ServerKey),
    /// The workspace is not trusted; nothing was started.
    Untrusted(ServerKey),
    /// Nothing may run for this file.
    OffLimits(ServerKey),
    /// This server named the file, and the user has not said yet whether it
    /// may answer in library files.
    AskLibraries(ServerKey),
    /// The user keeps servers out of the libraries of the project.
    NoLibraries,
    /// Startup already failed and has not been forgotten.
    Failed,
}

/// Completion message sent from a background startup task to the sync loop.
pub(super) struct StartFinished {
    pub(super) id: u64,
    pub(super) key: ServerKey,
    pub(super) settings: Option<Value>,
    pub(super) result: Result<(LspClient, IncomingReceiver), StartError>,
}

/// Result of applying a [`StartFinished`] message to [`super::manager::LspManager`].
pub(super) enum StartComplete {
    /// Server initialized and registered.
    Attached(ServerKey, Arc<LspClient>),
    /// Server failed to start; failure was recorded.
    Failed(ServerKey),
    /// Startup was cancelled or superseded before it finished.
    Ignored,
}

#[derive(Debug)]
pub(super) struct StartingServer {
    pub(super) id: u64,
    pub(super) abort: AbortHandle,
}

/// Root discovery output for one configured server definition.
pub(super) struct ResolvedRoot {
    pub(super) def: ServerDefinition,
    pub(super) key: ServerKey,
    pub(super) reusable_running: Option<ServerKey>,
    pub(super) reusable_starting: Option<ServerKey>,
}

/// Runs [`find_root`] and [`repository_of`] on Tokio's blocking thread pool.
pub(super) async fn resolve_roots(
    file: PathBuf,
    definitions: Vec<ServerDefinition>,
    running: Vec<ServerKey>,
    starting: Vec<ServerKey>,
) -> Vec<ResolvedRoot> {
    tokio::task::spawn_blocking(move || {
        resolve_roots_blocking(&file, definitions, &running, &starting)
    })
    .await
    .unwrap_or_default()
}

fn resolve_roots_blocking(
    file: &Path,
    definitions: Vec<ServerDefinition>,
    running: &[ServerKey],
    starting: &[ServerKey],
) -> Vec<ResolvedRoot> {
    let file_repo = repository_of(file).map(Path::to_path_buf);
    let running_repos: Vec<(&ServerKey, Option<PathBuf>)> = running
        .iter()
        .filter(|k| file.starts_with(&k.root))
        .map(|k| (k, repository_of(&k.root).map(Path::to_path_buf)))
        .collect();
    let starting_repos: Vec<(&ServerKey, Option<PathBuf>)> = starting
        .iter()
        .filter(|k| file.starts_with(&k.root))
        .map(|k| (k, repository_of(&k.root).map(Path::to_path_buf)))
        .collect();

    definitions
        .into_iter()
        .map(|def| {
            let key = ServerKey {
                name: def.name.clone(),
                root: find_root(file, &def.root_markers),
            };
            let reusable_running = find_reusable(&def.name, file_repo.as_deref(), &running_repos);
            let reusable_starting = find_reusable(&def.name, file_repo.as_deref(), &starting_repos);
            ResolvedRoot {
                def,
                key,
                reusable_running,
                reusable_starting,
            }
        })
        .collect()
}

fn find_reusable(
    name: &str,
    file_repo: Option<&Path>,
    candidates: &[(&ServerKey, Option<PathBuf>)],
) -> Option<ServerKey> {
    candidates
        .iter()
        .filter(|(k, repo)| k.name == name && repo.as_deref() == file_repo)
        .max_by_key(|(k, _)| k.root.components().count())
        .map(|(k, _)| (*k).clone())
}

/// Shuts down multiple shared clients concurrently using a [`JoinSet`].
pub(super) async fn shutdown_all_concurrent(clients: Vec<Arc<LspClient>>) {
    let mut tasks = JoinSet::new();
    for client in clients {
        tasks.spawn(shutdown_shared(client));
    }
    while tasks.join_next().await.is_some() {}
}

/// Shuts down one shared client if this is the last handle, else sends `exit`.
pub(super) async fn shutdown_shared(client: Arc<LspClient>) {
    match Arc::try_unwrap(client) {
        Ok(client) => client.shutdown().await,
        // Someone still holds it (an in-flight request); dropping the last
        // handle kills the process.
        Err(client) => {
            let _ = client.notify::<lsp_types::ExitNotification>(&());
        }
    }
}

/// The workspace root for `file`: the nearest ancestor directory holding one
/// of `markers`, else the nearest `.git` root, else the file's directory.
///
/// A `Cargo.toml` marker climbs further to the enclosing Cargo workspace
/// (the outermost `Cargo.toml` with a `[workspace]` table), like
/// nvim-lspconfig's `cargo metadata` lookup, so member crates share one
/// rust-analyzer.
///
/// The root is never above the file's own git repository, so a clone or
/// worktree inside another project cannot borrow that project's trust.
#[must_use]
pub fn find_root(file: &Path, markers: &[String]) -> PathBuf {
    let start = start_dir(file);
    let repository = repository_of(file);
    let ancestors = || {
        start
            .ancestors()
            .take_while(|dir| repository.is_none_or(|top| dir.starts_with(top)))
    };
    let nearest = ancestors().find(|dir| markers.iter().any(|m| dir.join(m).exists()));
    if let Some(dir) = nearest {
        if markers.iter().any(|m| m == "Cargo.toml") && dir.join("Cargo.toml").is_file() {
            let workspace = ancestors().filter(|d| is_cargo_workspace(d)).last();
            return workspace.unwrap_or(dir).to_path_buf();
        }
        return dir.to_path_buf();
    }
    repository.unwrap_or(start).to_path_buf()
}

/// `path` when it is a directory, else the directory it is in.
fn start_dir(path: &Path) -> &Path {
    if path.is_dir() {
        path
    } else {
        path.parent().unwrap_or(path)
    }
}

/// The nearest directory at or above `path` with a `.git` in it.
fn repository_of(path: &Path) -> Option<&Path> {
    start_dir(path)
        .ancestors()
        .find(|dir| dir.join(".git").exists())
}

fn is_cargo_workspace(dir: &Path) -> bool {
    /// Longer than any such file.
    const MAX_BYTES: u64 = 1024 * 1024;
    let text = read_small(&dir.join("Cargo.toml"), MAX_BYTES);
    let text = text.ok().and_then(|text| String::from_utf8(text).ok());
    text.is_some_and(|text| text.lines().any(|l| l.trim() == "[workspace]"))
}

/// Answers for server-to-client requests that need no UI.
///
/// `workspace/configuration` is answered from the server's `settings`:
/// each item's dotted `section` (`Lua.workspace`) is looked up in it, an
/// item without a section gets all of it, and anything missing is `null`.
/// Returns `None` for requests the editor must handle itself
/// (`workspace/applyEdit`, `window/showMessageRequest`, ...).
#[must_use]
pub fn default_response(
    req: &Request,
    settings: Option<&Value>,
) -> Option<Result<Value, ResponseError>> {
    match req.method.as_str() {
        "workspace/configuration" => {
            let items = req
                .params
                .as_ref()
                .and_then(|p| p.get("items"))
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let answers = items
                .iter()
                .map(|item| {
                    let Some(settings) = settings else {
                        return Value::Null;
                    };
                    match item.get("section").and_then(Value::as_str) {
                        None | Some("") => settings.clone(),
                        Some(section) => section
                            .split('.')
                            .try_fold(settings, |v, part| v.get(part))
                            .cloned()
                            .unwrap_or(Value::Null),
                    }
                })
                .collect();
            Some(Ok(Value::Array(answers)))
        }
        "window/workDoneProgress/create"
        | "client/registerCapability"
        | "client/unregisterCapability"
        | "workspace/diagnostic/refresh"
        | "workspace/semanticTokens/refresh"
        | "workspace/inlayHint/refresh"
        | "workspace/codeLens/refresh"
        | "workspace/foldingRange/refresh" => Some(Ok(Value::Null)),
        "workspace/workspaceFolders" => Some(Ok(Value::Null)),
        method if method.starts_with("$/") => Some(Err(ResponseError::new(
            error_codes::METHOD_NOT_FOUND,
            format!("{method} is not supported"),
        ))),
        _ => None,
    }
}
