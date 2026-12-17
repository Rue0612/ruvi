//! One running language server: spawn, `initialize`, typed requests,
//! document versions and shutdown.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use lsp_types::notification::{
    DidChangeTextDocument, DidCloseTextDocument, DidOpenTextDocument, DidSaveTextDocument, Exit,
    Initialized, Notification,
};
use lsp_types::request::{Initialize, Request, Shutdown};
use lsp_types::{
    ClientCapabilities, ClientInfo, CodeActionCapabilityResolveSupport,
    CodeActionClientCapabilities, CodeActionKindLiteralSupport, CodeActionLiteralSupport,
    CompletionClientCapabilities, CompletionItemCapability, DidChangeTextDocumentParams,
    DidCloseTextDocumentParams, DidOpenTextDocumentParams, DidSaveTextDocumentParams,
    GeneralClientCapabilities, GotoCapability, HoverClientCapabilities, InitializeParams,
    InitializeResult, InitializedParams, MarkupKind, PublishDiagnosticsClientCapabilities,
    ReferenceClientCapabilities, RenameClientCapabilities, ServerCapabilities, ServerInfo,
    TextDocumentClientCapabilities, TextDocumentContentChangeEvent, TextDocumentIdentifier,
    TextDocumentItem, TextDocumentSyncClientCapabilities, Uri, VersionedTextDocumentIdentifier,
    WindowClientCapabilities, WorkspaceClientCapabilities, WorkspaceEditClientCapabilities,
    WorkspaceFolder,
};
use ropey::Rope;
use ruvi_core::tx::BufferVersion;
use serde_json::Value;
use thiserror::Error;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, BufReader};
use tokio::process::{Child, Command};

use super::capabilities::{self, Registrations, SavePolicy, save_policy};
use super::connection::{Connection, RequestError};
use super::encoding::PositionEncoding;
use super::mailbox::IncomingReceiver;
use super::uri::path_to_uri;
use crate::jsonrpc::{RequestId, ResponseError};

/// How long `shutdown` waits for the server before killing it.
pub const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(2);

/// The program that runs a language server over stdio.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerCommand {
    /// Executable (absolute, or looked up in `$PATH`).
    pub program: PathBuf,
    /// Arguments, e.g. `["--stdio"]`.
    pub args: Vec<String>,
}

/// Per-server settings sent in `initialize`.
#[derive(Clone, Debug, PartialEq)]
pub struct ClientOptions {
    /// Server name used in logs (`rust_analyzer`, `clangd`, ...).
    pub server_name: String,
    /// Absolute workspace root (becomes the single workspace folder).
    pub root: PathBuf,
    /// Server-specific `initializationOptions`.
    pub initialization_options: Option<Value>,
}

/// Why a server could not be started.
#[derive(Debug, Error)]
pub enum StartError {
    /// The executable could not be launched.
    #[error("could not start {program}: {source}")]
    Spawn {
        /// Program that failed.
        program: PathBuf,
        /// OS error.
        source: std::io::Error,
    },
    /// The workspace root is not an absolute path.
    #[error("workspace root {0} is not an absolute path")]
    BadRoot(PathBuf),
    /// `initialize` failed.
    #[error("initialize failed: {0}")]
    Initialize(#[from] RequestError),
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Converts Ruvi's `u64` buffer version to LSP's `integer` version.
#[must_use]
pub fn lsp_version(version: BufferVersion) -> i32 {
    i32::try_from(version.0).unwrap_or(i32::MAX)
}

/// A connected, initialized language server.
#[derive(Debug)]
pub struct LspClient {
    name: String,
    conn: Connection,
    child: Option<Child>,
    capabilities: ServerCapabilities,
    registrations: Mutex<Registrations>,
    server_info: Option<ServerInfo>,
    encoding: PositionEncoding,
    documents: Mutex<HashMap<Uri, i32>>,
}

impl LspClient {
    /// Spawns `command` in `options.root` and runs the `initialize`
    /// handshake over its stdio. The server's stderr goes to the log.
    ///
    /// Must run inside a tokio runtime. The process is killed if the client
    /// is dropped without [`LspClient::shutdown`].
    ///
    /// # Errors
    ///
    /// See [`StartError`].
    pub async fn spawn(
        command: &ServerCommand,
        options: ClientOptions,
    ) -> Result<(Self, IncomingReceiver), StartError> {
        if !options.root.is_absolute() {
            return Err(StartError::BadRoot(options.root));
        }
        let spawn_err = |source| StartError::Spawn {
            program: command.program.clone(),
            source,
        };
        let mut child = Command::new(&command.program)
            .args(&command.args)
            .current_dir(&options.root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(spawn_err)?;
        let missing = || spawn_err(std::io::Error::other("missing stdio pipe"));
        let stdin = child.stdin.take().ok_or_else(missing)?;
        let stdout = child.stdout.take().ok_or_else(missing)?;
        if let Some(stderr) = child.stderr.take() {
            let name = options.server_name.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(stderr).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    tracing::debug!(target: "ruvi::lsp", "{name} stderr: {line}");
                }
            });
        }
        let (mut client, incoming) = Self::initialize(stdout, stdin, options).await?;
        client.child = Some(child);
        Ok((client, incoming))
    }

    /// Runs the `initialize` handshake over an already connected stream
    /// (a TCP socket, or an in-memory pipe in tests).
    ///
    /// # Errors
    ///
    /// See [`StartError`].
    pub async fn initialize<R, W>(
        reader: R,
        writer: W,
        options: ClientOptions,
    ) -> Result<(Self, IncomingReceiver), StartError>
    where
        R: AsyncRead + Unpin + Send + 'static,
        W: AsyncWrite + Unpin + Send + 'static,
    {
        let root_uri =
            path_to_uri(&options.root).ok_or_else(|| StartError::BadRoot(options.root.clone()))?;
        let (conn, incoming) = Connection::start(reader, writer);
        let params = initialize_params(&options.root, root_uri, options.initialization_options);
        let value = conn
            .request(Initialize::METHOD, Some(to_value(&params)))
            .await?;
        let result: InitializeResult =
            serde_json::from_value(value).map_err(|err| RequestError::Decode(err.to_string()))?;
        conn.notify(Initialized::METHOD, Some(to_value(&InitializedParams {})))?;

        let encoding =
            PositionEncoding::from_server(result.capabilities.position_encoding.as_ref());
        tracing::info!(
            target: "ruvi::lsp",
            "{} initialized ({:?}, position encoding {encoding:?})",
            options.server_name,
            result.server_info.as_ref().map(|i| i.name.as_str()),
        );
        let client = Self {
            name: options.server_name,
            conn,
            child: None,
            capabilities: result.capabilities,
            registrations: Mutex::default(),
            server_info: result.server_info,
            encoding,
            documents: Mutex::default(),
        };
        Ok((client, incoming))
    }

    /// Server name from [`ClientOptions::server_name`].
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// What the server said it can do in `initialize`. Features it
    /// registers later are in [`LspClient::is_registered`].
    #[must_use]
    pub const fn capabilities(&self) -> &ServerCapabilities {
        &self.capabilities
    }

    /// Whether the server registered `method` at run time.
    #[must_use]
    pub fn is_registered(&self, method: &str) -> bool {
        lock(&self.registrations).has(method)
    }

    /// Applies and answers a `client/registerCapability` or
    /// `client/unregisterCapability` request; `None` for other methods.
    pub fn handle_registration(
        &self,
        method: &str,
        params: Option<&Value>,
    ) -> Option<Result<Value, ResponseError>> {
        lock(&self.registrations).handle_request(method, params)
    }

    /// Whether and how the server wants `textDocument/didSave`.
    #[must_use]
    pub fn save_policy(&self) -> Option<SavePolicy> {
        save_policy(&self.capabilities, &lock(&self.registrations))
    }

    /// What the server wants in `didChange`.
    #[must_use]
    pub fn change_kind(&self) -> lsp_types::TextDocumentSyncKind {
        capabilities::change_kind(&self.capabilities)
    }

    /// The server's self-reported name and version.
    #[must_use]
    pub const fn server_info(&self) -> Option<&ServerInfo> {
        self.server_info.as_ref()
    }

    /// The negotiated `positionEncoding`.
    #[must_use]
    pub const fn position_encoding(&self) -> PositionEncoding {
        self.encoding
    }

    /// The underlying JSON-RPC connection.
    #[must_use]
    pub const fn connection(&self) -> &Connection {
        &self.conn
    }

    /// Sends a typed request. Dropping the future cancels it.
    ///
    /// # Errors
    ///
    /// See [`RequestError`].
    pub async fn request<R: Request>(&self, params: R::Params) -> Result<R::Result, RequestError> {
        let value = self
            .conn
            .request(R::METHOD, Some(to_value(&params)))
            .await?;
        serde_json::from_value(value).map_err(|err| RequestError::Decode(err.to_string()))
    }

    /// Sends a typed request about one document version. If the document
    /// changed (or closed) before the answer arrived, the answer is dropped
    /// and [`RequestError::Stale`] is returned, so the UI never shows hover,
    /// completion or diagnostics positions computed for old text.
    ///
    /// # Errors
    ///
    /// See [`RequestError`].
    pub async fn document_request<R: Request>(
        &self,
        uri: &Uri,
        version: BufferVersion,
        params: R::Params,
    ) -> Result<R::Result, RequestError> {
        let result = self.request::<R>(params).await?;
        if self.document_version(uri) == Some(lsp_version(version)) {
            Ok(result)
        } else {
            Err(RequestError::Stale)
        }
    }

    /// Sends a typed notification.
    ///
    /// # Errors
    ///
    /// [`RequestError::Closed`] if the connection is gone.
    pub fn notify<N: Notification>(&self, params: &N::Params) -> Result<(), RequestError> {
        self.conn.notify(N::METHOD, Some(to_value(&params)))
    }

    /// Answers a server-to-client request from the [`IncomingReceiver`] mailbox.
    ///
    /// # Errors
    ///
    /// [`RequestError::Closed`] if the connection is gone.
    pub fn respond(
        &self,
        id: RequestId,
        result: Result<Value, ResponseError>,
    ) -> Result<(), RequestError> {
        self.conn.respond(id, result)
    }

    /// The version the server last saw for `uri`, if it is open.
    #[must_use]
    pub fn document_version(&self, uri: &Uri) -> Option<i32> {
        lock(&self.documents).get(uri).copied()
    }

    /// Sends `textDocument/didOpen` and starts tracking the document.
    ///
    /// # Errors
    ///
    /// [`RequestError::Closed`] if the connection is gone.
    pub fn did_open(
        &self,
        uri: Uri,
        language_id: &str,
        version: BufferVersion,
        text: String,
    ) -> Result<(), RequestError> {
        let version = lsp_version(version);
        lock(&self.documents).insert(uri.clone(), version);
        self.notify::<DidOpenTextDocument>(&DidOpenTextDocumentParams {
            text_document: TextDocumentItem {
                uri,
                language_id: language_id.to_owned(),
                version,
                text,
            },
        })
    }

    /// Sends `textDocument/didChange` with the new version.
    ///
    /// # Errors
    ///
    /// [`RequestError::Closed`] if the connection is gone.
    pub fn did_change(
        &self,
        uri: Uri,
        version: BufferVersion,
        content_changes: Vec<TextDocumentContentChangeEvent>,
    ) -> Result<(), RequestError> {
        let version = lsp_version(version);
        lock(&self.documents).insert(uri.clone(), version);
        self.notify::<DidChangeTextDocument>(&DidChangeTextDocumentParams {
            text_document: VersionedTextDocumentIdentifier { uri, version },
            content_changes,
        })
    }

    /// Sends `textDocument/didSave` if the server asked for it, with the
    /// saved `text` if it asked for that too. Does nothing otherwise.
    ///
    /// # Errors
    ///
    /// [`RequestError::Closed`] if the connection is gone.
    pub fn did_save(&self, uri: Uri, text: &Rope) -> Result<(), RequestError> {
        let Some(policy) = self.save_policy() else {
            return Ok(());
        };
        self.notify::<DidSaveTextDocument>(&DidSaveTextDocumentParams {
            text_document: TextDocumentIdentifier { uri },
            text: policy.include_text.then(|| text.to_string()),
        })
    }

    /// Sends `textDocument/didClose` and stops tracking the document.
    ///
    /// # Errors
    ///
    /// [`RequestError::Closed`] if the connection is gone.
    pub fn did_close(&self, uri: Uri) -> Result<(), RequestError> {
        lock(&self.documents).remove(&uri);
        self.notify::<DidCloseTextDocument>(&DidCloseTextDocumentParams {
            text_document: TextDocumentIdentifier { uri },
        })
    }

    /// Sends `shutdown` then `exit` and waits for the process, killing it
    /// after [`SHUTDOWN_TIMEOUT`].
    pub async fn shutdown(mut self) {
        let polite = tokio::time::timeout(SHUTDOWN_TIMEOUT, self.request::<Shutdown>(())).await;
        if !matches!(polite, Ok(Ok(()))) {
            tracing::debug!(target: "ruvi::lsp", "{}: shutdown not acknowledged", self.name);
        }
        let _ = self.notify::<Exit>(&());
        if let Some(mut child) = self.child.take()
            && tokio::time::timeout(SHUTDOWN_TIMEOUT, child.wait())
                .await
                .is_err()
        {
            tracing::warn!(target: "ruvi::lsp", "{}: did not exit, killing it", self.name);
            let _ = child.kill().await;
        }
    }
}

fn to_value<T: serde::Serialize>(value: &T) -> Value {
    // lsp-types params are plain data; serializing them cannot fail.
    serde_json::to_value(value).unwrap_or(Value::Null)
}

fn initialize_params(
    root: &Path,
    root_uri: Uri,
    initialization_options: Option<Value>,
) -> InitializeParams {
    let folder_name = root.file_name().map_or_else(
        || root.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    InitializeParams {
        process_id: Some(std::process::id()),
        initialization_options,
        capabilities: client_capabilities(),
        workspace_folders: Some(vec![WorkspaceFolder {
            uri: root_uri,
            name: folder_name,
        }]),
        client_info: Some(ClientInfo {
            name: "ruvi".into(),
            version: Some(crate::protocols_version().into()),
        }),
        ..InitializeParams::default()
    }
}

fn goto() -> GotoCapability {
    GotoCapability {
        dynamic_registration: Some(false),
        link_support: Some(false),
    }
}

/// What Ruvi tells servers it supports. Grows as features land (T4.2a/b).
#[must_use]
pub fn client_capabilities() -> ClientCapabilities {
    ClientCapabilities {
        general: Some(GeneralClientCapabilities {
            position_encodings: Some(PositionEncoding::offered()),
            ..GeneralClientCapabilities::default()
        }),
        text_document: Some(TextDocumentClientCapabilities {
            synchronization: Some(TextDocumentSyncClientCapabilities {
                // Servers may register didSave (and its includeText) later.
                dynamic_registration: Some(true),
                did_save: Some(true),
                ..TextDocumentSyncClientCapabilities::default()
            }),
            hover: Some(HoverClientCapabilities {
                content_format: Some(vec![MarkupKind::Markdown, MarkupKind::PlainText]),
                ..HoverClientCapabilities::default()
            }),
            completion: Some(CompletionClientCapabilities {
                dynamic_registration: Some(false),
                completion_item: Some(CompletionItemCapability {
                    // Tabstop navigation is not built yet: servers send plain text.
                    snippet_support: Some(false),
                    deprecated_support: Some(true),
                    label_details_support: Some(true),
                    ..CompletionItemCapability::default()
                }),
                context_support: Some(true),
                ..CompletionClientCapabilities::default()
            }),
            definition: Some(goto()),
            declaration: Some(goto()),
            type_definition: Some(goto()),
            implementation: Some(goto()),
            references: Some(ReferenceClientCapabilities::default()),
            rename: Some(RenameClientCapabilities {
                dynamic_registration: Some(false),
                prepare_support: Some(false),
                ..RenameClientCapabilities::default()
            }),
            code_action: Some(CodeActionClientCapabilities {
                dynamic_registration: Some(false),
                is_preferred_support: Some(true),
                disabled_support: Some(true),
                data_support: Some(true),
                resolve_support: Some(CodeActionCapabilityResolveSupport {
                    properties: vec!["edit".to_owned()],
                }),
                code_action_literal_support: Some(CodeActionLiteralSupport {
                    code_action_kind: CodeActionKindLiteralSupport {
                        value_set: [
                            "quickfix",
                            "refactor",
                            "refactor.extract",
                            "refactor.inline",
                            "refactor.rewrite",
                            "source",
                            "source.organizeImports",
                        ]
                        .map(str::to_owned)
                        .to_vec(),
                    },
                }),
                ..CodeActionClientCapabilities::default()
            }),
            publish_diagnostics: Some(PublishDiagnosticsClientCapabilities {
                version_support: Some(true),
                ..PublishDiagnosticsClientCapabilities::default()
            }),
            ..TextDocumentClientCapabilities::default()
        }),
        window: Some(WindowClientCapabilities {
            work_done_progress: Some(true),
            ..WindowClientCapabilities::default()
        }),
        workspace: Some(WorkspaceClientCapabilities {
            workspace_folders: Some(true),
            configuration: Some(true),
            // Edits come in answers; `workspace/applyEdit` is not handled.
            apply_edit: Some(false),
            workspace_edit: Some(WorkspaceEditClientCapabilities {
                document_changes: Some(true),
                resource_operations: Some(Vec::new()),
                ..WorkspaceEditClientCapabilities::default()
            }),
            ..WorkspaceClientCapabilities::default()
        }),
        ..ClientCapabilities::default()
    }
}
