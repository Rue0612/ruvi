//! One running plugin process: spawn, `initialize`, requests, shutdown.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use thiserror::Error;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};

use super::options::HostOptions;
use crate::lsp::connection::{Connection, ConnectionOptions, RequestError};
use crate::lsp::mailbox::IncomingReceiver;
use crate::plugin::{
    Capability, EVENT_NAMES, InitializeParams, InitializeResult, PROTOCOL_VERSION, methods,
};

/// Everything needed to start a plugin process.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Launch {
    /// Plugin name (the `[[plugin]]` name; also the data directory name).
    pub name: String,
    /// Program and arguments from `[run] command` in `ruvi-plugin.toml`. The
    /// program is run directly, never through a shell. A relative path that
    /// contains a `/` is resolved against `cwd`.
    pub command: Vec<String>,
    /// Working directory: the plugin's source directory.
    pub cwd: PathBuf,
    /// Directory the plugin owns for its state (created before the start).
    pub data_dir: PathBuf,
    /// Project root, when Ruvi found one.
    pub root: Option<PathBuf>,
    /// What the plugin may do, sent in `initialize`.
    pub granted: Vec<Capability>,
}

/// Why a plugin could not be started.
#[derive(Debug, Error)]
pub enum StartError {
    /// `[run] command` is empty.
    #[error("the plugin has no command to run")]
    NoCommand,
    /// The data directory could not be created.
    #[error("cannot create {path}: {source}")]
    DataDir {
        /// Directory.
        path: PathBuf,
        /// OS error.
        source: std::io::Error,
    },
    /// The process could not be launched.
    #[error("cannot run `{program}`: {source}")]
    Spawn {
        /// Program that failed.
        program: String,
        /// OS error.
        source: std::io::Error,
    },
    /// The plugin did not answer `initialize` in time.
    #[error("no answer to `initialize` after {0:?}")]
    Timeout(Duration),
    /// `initialize` failed or its answer was malformed.
    #[error("`initialize` failed: {0}")]
    Initialize(#[from] RequestError),
    /// The plugin speaks another protocol version.
    #[error("the plugin speaks protocol {found}, Ruvi speaks {PROTOCOL_VERSION}")]
    Version {
        /// Version in the plugin's answer.
        found: u32,
    },
}

/// A started plugin: the process, its connection and what it subscribed to.
#[derive(Debug)]
pub struct Session {
    /// The JSON-RPC connection to the plugin.
    pub conn: Arc<Connection>,
    child: Child,
    /// Editor events the plugin asked for in `initialize`.
    pub subscribed: BTreeSet<String>,
}

/// Resolves the program: a relative path with a `/` is relative to `cwd`.
fn resolve_program(program: &str, cwd: &Path) -> PathBuf {
    let path = Path::new(program);
    if path.is_relative() && program.contains('/') {
        cwd.join(path)
    } else {
        path.to_path_buf()
    }
}

impl Session {
    /// Spawns the plugin and runs the `initialize` handshake. Must run
    /// inside a tokio runtime. Returns the session and the mailbox of what
    /// the plugin sends.
    ///
    /// The process is killed if the session is dropped without
    /// [`Session::shutdown`].
    ///
    /// # Errors
    ///
    /// See [`StartError`]. On failure the process is already gone.
    pub async fn start(
        launch: &Launch,
        options: &HostOptions,
    ) -> Result<(Self, IncomingReceiver), StartError> {
        let Some((program, args)) = launch.command.split_first() else {
            return Err(StartError::NoCommand);
        };
        std::fs::create_dir_all(&launch.data_dir).map_err(|source| StartError::DataDir {
            path: launch.data_dir.clone(),
            source,
        })?;
        let mut child = Command::new(resolve_program(program, &launch.cwd))
            .args(args)
            .current_dir(&launch.cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|source| StartError::Spawn {
                program: program.clone(),
                source,
            })?;
        let missing = || StartError::Spawn {
            program: program.clone(),
            source: std::io::Error::other("missing stdio pipe"),
        };
        let stdin = child.stdin.take().ok_or_else(missing)?;
        let stdout = child.stdout.take().ok_or_else(missing)?;
        if let Some(stderr) = child.stderr.take() {
            let name = launch.name.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(stderr).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    tracing::info!(target: "ruvi::plugin", "{name}: {line}");
                }
            });
        }
        let (conn, incoming) = Connection::start_with(
            stdout,
            stdin,
            ConnectionOptions {
                max_frame_len: options.max_message_len,
                label: "plugin",
            },
        );
        let params = InitializeParams {
            protocol_version: PROTOCOL_VERSION,
            ruvi_version: env!("CARGO_PKG_VERSION").to_owned(),
            name: launch.name.clone(),
            granted: launch.granted.clone(),
            data_dir: launch.data_dir.clone(),
            root: launch.root.clone(),
        };
        // Dropping `child` on an error below kills the process.
        let value = tokio::time::timeout(
            options.startup_timeout,
            conn.request(
                methods::INITIALIZE,
                Some(serde_json::to_value(&params).unwrap_or(Value::Null)),
            ),
        )
        .await
        .map_err(|_| StartError::Timeout(options.startup_timeout))??;
        let result: InitializeResult =
            serde_json::from_value(value).map_err(|err| RequestError::Decode(err.to_string()))?;
        if result.protocol_version != PROTOCOL_VERSION {
            return Err(StartError::Version {
                found: result.protocol_version,
            });
        }
        conn.notify(methods::INITIALIZED, None)?;

        let may_subscribe = launch.granted.contains(&Capability::EditorRead);
        let mut subscribed = BTreeSet::new();
        for event in result.subscribe {
            if !EVENT_NAMES.contains(&event.as_str()) {
                tracing::warn!(plugin = %launch.name, %event, "unknown event in `subscribe`");
            } else if !may_subscribe {
                tracing::warn!(plugin = %launch.name, %event, "`subscribe` needs editor-read");
            } else {
                subscribed.insert(event);
            }
        }
        let session = Self {
            conn: Arc::new(conn),
            child,
            subscribed,
        };
        Ok((session, incoming))
    }

    /// Asks the plugin to finish (`shutdown`, then `exit`) and waits up to
    /// `timeout` for each step before killing the process.
    pub async fn shutdown(mut self, timeout: Duration) {
        let polite =
            tokio::time::timeout(timeout, self.conn.request(methods::SHUTDOWN, None)).await;
        if !matches!(polite, Ok(Ok(_))) {
            tracing::debug!(target: "ruvi::plugin", "shutdown not acknowledged");
        }
        let _ = self.conn.notify(methods::EXIT, None);
        if tokio::time::timeout(timeout, self.child.wait())
            .await
            .is_err()
        {
            tracing::warn!(target: "ruvi::plugin", "plugin did not exit, killing it");
            let _ = self.child.kill().await;
        }
    }

    /// Kills the process at once (it already broke the protocol or died).
    pub async fn kill(mut self) {
        let _ = self.child.kill().await;
    }
}
