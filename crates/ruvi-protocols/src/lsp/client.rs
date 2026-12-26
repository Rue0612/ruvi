//! One running language server: spawn, `initialize`, typed requests,
//! document versions and shutdown.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use lsp_types::notification::{
    DidChangeTextDocument, DidCloseTextDocument, DidOpenTextDocument, DidSaveTextDocument, Exit,
    Initialized, Notification,
};
use lsp_types::request::{Initialize, Request, Shutdown};
use lsp_types::{
    ClientInfo, DidChangeTextDocumentParams, DidCloseTextDocumentParams, DidOpenTextDocumentParams,
    DidSaveTextDocumentParams, InitializeParams, InitializeResult, InitializedParams,
    ServerCapabilities, ServerInfo, TextDocumentContentChangeEvent, TextDocumentIdentifier,
    TextDocumentItem, Uri, VersionedTextDocumentIdentifier, WorkspaceFolder,
};
use ropey::Rope;
use ruvi_core::tx::BufferVersion;
use serde_json::Value;
use thiserror::Error;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, BufReader};
use tokio::process::{Child, Command};

use super::capabilities::{self, Registrations, SavePolicy, save_policy};
use super::client_capabilities::client_capabilities;
use super::connection::{Connection, RequestError};
use super::encoding::PositionEncoding;
use super::mailbox::IncomingReceiver;
use super::uri::path_to_uri;
use crate::jsonrpc::{RequestId, ResponseError};

/// How long `initialize` waits for the server to reply before giving up.
pub const INITIALIZE_TIMEOUT: Duration = Duration::from_secs(30);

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
    /// The server did not answer `initialize` in time.
    #[error("no answer to `initialize` after {0:?}")]
    Timeout(Duration),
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
        Self::spawn_with_timeout(command, options, INITIALIZE_TIMEOUT).await
    }

    /// Like [`LspClient::spawn`], with an explicit timeout for the
    /// `initialize` request.
    ///
    /// # Errors
    ///
    /// See [`StartError`].
    pub async fn spawn_with_timeout(
        command: &ServerCommand,
        options: ClientOptions,
        initialize_timeout: Duration,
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
        let (mut client, incoming) =
            Self::initialize_with_timeout(stdout, stdin, options, initialize_timeout).await?;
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
        Self::initialize_with_timeout(reader, writer, options, INITIALIZE_TIMEOUT).await
    }

    /// Like [`LspClient::initialize`], with an explicit timeout for the
    /// `initialize` request.
    ///
    /// # Errors
    ///
    /// See [`StartError`].
    pub async fn initialize_with_timeout<R, W>(
        reader: R,
        writer: W,
        options: ClientOptions,
        initialize_timeout: Duration,
    ) -> Result<(Self, IncomingReceiver), StartError>
    where
        R: AsyncRead + Unpin + Send + 'static,
        W: AsyncWrite + Unpin + Send + 'static,
    {
        let root_uri =
            path_to_uri(&options.root).ok_or_else(|| StartError::BadRoot(options.root.clone()))?;
        let (conn, incoming) = Connection::start(reader, writer);
        let params = initialize_params(&options.root, root_uri, options.initialization_options);
        let value = tokio::time::timeout(
            initialize_timeout,
            conn.request_typed(Initialize::METHOD, Some(&params)),
        )
        .await
        .map_err(|_| StartError::Timeout(initialize_timeout))??;
        let result: InitializeResult =
            serde_json::from_value(value).map_err(|err| RequestError::Decode(err.to_string()))?;
        conn.notify_typed(Initialized::METHOD, Some(&InitializedParams {}))?;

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
        let value = self.conn.request_typed(R::METHOD, Some(&params)).await?;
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
        if self.is_current(uri, version) {
            Ok(result)
        } else {
            Err(RequestError::Stale)
        }
    }

    /// Whether `version` is the text of `uri` this server heard last.
    pub(super) fn is_current(&self, uri: &Uri, version: BufferVersion) -> bool {
        self.document_version(uri) == Some(lsp_version(version))
    }

    /// Sends a typed notification.
    ///
    /// # Errors
    ///
    /// [`RequestError::Closed`] if the connection is gone.
    pub fn notify<N: Notification>(&self, params: &N::Params) -> Result<(), RequestError> {
        self.conn.notify_typed(N::METHOD, Some(params))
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

    /// Records `uri` at `version` and sends a pre-encoded `didOpen` frame.
    pub(super) fn did_open_raw(
        &self,
        uri: Uri,
        version: BufferVersion,
        frame: Arc<[u8]>,
    ) -> Result<(), RequestError> {
        lock(&self.documents).insert(uri, lsp_version(version));
        self.conn.notify_raw(frame)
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

    /// Records `uri` at `version` and sends a pre-encoded `didChange` frame.
    pub(super) fn did_change_raw(
        &self,
        uri: Uri,
        version: BufferVersion,
        frame: Arc<[u8]>,
    ) -> Result<(), RequestError> {
        lock(&self.documents).insert(uri, lsp_version(version));
        self.conn.notify_raw(frame)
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
