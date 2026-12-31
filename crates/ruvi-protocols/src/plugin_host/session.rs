//! One running plugin process: spawn, `initialize`, requests, shutdown.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use ruvi_core::persistence::create_private_dir;
use ruvi_core::plugin_env::plugin_env;
use ruvi_core::sandbox::{
    BUBBLEWRAP_ERROR_PREFIX, PRIVATE_TMP_DIR, PluginSandbox, Refused, ReportLine, SandboxPolicy,
    SandboxReport, find_program,
};
use serde_json::Value;
use thiserror::Error;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, ChildStderr, Command};

use super::group::Group;
use super::launch::Launch;
use super::options::HostOptions;
use super::site_gate::SiteGate;
use crate::error_lines::log_error_lines;
use crate::lsp::connection::{Connection, ConnectionOptions, RequestError};
use crate::lsp::mailbox::IncomingReceiver;
use crate::plugin::{
    Capability, EVENT_NAMES, InitializeParams, InitializeResult, PROTOCOL_VERSION, methods,
};
use crate::site_filter::OnDenied;

/// Permissions of every plugin's private directories on Unix: owner
/// only (`0o700`), so local Unix sockets (`listen-local`) and plugin state
/// cannot be accessed by other users on the machine.
#[cfg(unix)]
pub const DATA_DIR_MODE: u32 = 0o700;

/// Creates `path` if missing and tightens its mode to [`DATA_DIR_MODE`] on Unix.
fn ensure_data_dir(path: &Path) -> Result<(), StartError> {
    create_private_dir(path).map_err(|source| StartError::DataDir {
        path: path.to_path_buf(),
        source,
    })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(DATA_DIR_MODE)).map_err(
            |source| StartError::DataDir {
                path: path.to_path_buf(),
                source,
            },
        )?;
    }
    Ok(())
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
    /// The sandbox could not be set up; the plugin did not run.
    #[error("sandbox: {0}")]
    Sandbox(String),
    /// It ended while it started, for its limit of memory.
    #[error("it {0}")]
    OutOfMemory(String),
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
    group: Group,
    /// Editor events the plugin asked for, in `initialize` or, later, with
    /// `editor/subscribe`.
    pub subscribed: BTreeSet<String>,
    /// What the user should know about the sandbox (none, or weaker than
    /// asked), when the kernel could not enforce all of it.
    pub sandbox_warning: Option<String>,
    /// Open for as long as the plugin runs.
    _sites: Option<SiteGate>,
}

/// How the process is started: the command to run and, when sandboxed, the
/// rules (kept to explain what the kernel could not enforce).
struct Spawn {
    command: Command,
    sandbox: Option<Sandboxed>,
    sites: Option<SiteGate>,
}

/// What a sandboxed start enforces.
struct Sandboxed {
    policy: SandboxPolicy,
    /// The trampoline runs inside bubblewrap.
    layered: bool,
}

/// Gives `command` only the environment `launch` allows: the basic
/// variables and the names the user listed, never the rest of Ruvi's.
fn set_env(command: &mut Command, launch: &Launch) {
    command
        .env_clear()
        .envs(plugin_env(std::env::vars_os(), &launch.env));
}

/// Builds the command for `launch`: the program itself, or the sandbox
/// trampoline that runs it.
fn spawn_command(
    launch: &Launch,
    group: &Group,
    program: &str,
    args: &[String],
    on_denied: Option<OnDenied>,
) -> Result<Spawn, StartError> {
    let sites = SiteGate::open(launch, on_denied)?;
    let Some(launcher) = &launch.sandbox else {
        let mut command = Command::new(resolve_program(program, &launch.cwd));
        command.args(args);
        set_env(&mut command, launch);
        return Ok(Spawn {
            command,
            sandbox: None,
            sites,
        });
    };
    let path_var = std::env::var_os("PATH");
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let resolved = find_program(program, &launch.cwd, path_var.as_deref()).ok_or_else(|| {
        StartError::Spawn {
            program: program.to_owned(),
            source: std::io::Error::from(std::io::ErrorKind::NotFound),
        }
    })?;
    let refused = |refused: Refused| StartError::Sandbox(refused.to_string());
    let mut policy = PluginSandbox {
        source: &launch.cwd,
        data_dir: &launch.data_dir,
        root: launch.root.as_ref(),
        granted: &launch.granted,
        own_files: &launch.own_files,
        program: &resolved,
        path_var: path_var.as_deref(),
        home: home.as_deref(),
    }
    .policy()
    .map_err(refused)?;
    policy.require_landlock = launcher.bubblewrap.is_none() && !launch.allow_unsandboxed;
    policy.plugin = Some(launch.name.clone());
    policy.site_filter = sites.as_ref().map(SiteGate::socket);
    // The folder, because each start of the service makes a new socket in it.
    if let Some(folder) = launch.service_socket.as_deref().and_then(Path::parent) {
        ensure_data_dir(folder)?;
        policy.show(folder).map_err(refused)?;
    }
    let tmp = launch.data_dir.join(PRIVATE_TMP_DIR);
    create_private_dir(&tmp).map_err(|source| StartError::DataDir {
        path: tmp.clone(),
        source,
    })?;
    let line = group.wrap(launcher.command_line(&policy, &resolved));
    let (executable, rest) = line.split_first().ok_or(StartError::NoCommand)?;
    let mut command = Command::new(executable);
    set_env(&mut command, launch);
    command
        .args(rest)
        .args(args)
        .env("TMPDIR", &tmp)
        .envs(group.var());
    Ok(Spawn {
        command,
        sandbox: Some(Sandboxed {
            policy,
            layered: launcher.bubblewrap.is_some(),
        }),
        sites,
    })
}

/// Reads the trampoline's report, the first line it writes on stderr.
/// Returns the warning for the user, if any.
async fn read_report(
    stderr: &mut BufReader<ChildStderr>,
    sandbox: &Sandboxed,
    timeout: Duration,
) -> Result<Option<String>, StartError> {
    let mut line = String::new();
    let read = tokio::time::timeout(timeout, stderr.read_line(&mut line))
        .await
        .map_err(|_| StartError::Timeout(timeout))?;
    if read.is_err() || line.is_empty() {
        return Err(StartError::Sandbox(
            "the sandbox ended without a report".to_owned(),
        ));
    }
    match SandboxReport::parse_line(&line) {
        Some(ReportLine::Report(report)) => Ok(report.warning(&sandbox.policy, sandbox.layered)),
        Some(ReportLine::Error(reason)) => Err(StartError::Sandbox(reason)),
        // bubblewrap could not build the namespaces (for example when the
        // system forbids unprivileged user namespaces).
        None if line.starts_with(BUBBLEWRAP_ERROR_PREFIX) => Err(StartError::Sandbox(format!(
            "bubblewrap failed: {}",
            line[BUBBLEWRAP_ERROR_PREFIX.len()..].trim_end()
        ))),
        None => Err(StartError::Sandbox(format!(
            "unexpected first line: {}",
            line.trim_end()
        ))),
    }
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

fn initialize_params(launch: &Launch) -> InitializeParams {
    InitializeParams {
        protocol_version: PROTOCOL_VERSION,
        ruvi_version: env!("CARGO_PKG_VERSION").to_owned(),
        name: launch.name.clone(),
        granted: launch.granted.clone(),
        data_dir: launch.data_dir.clone(),
        root: launch.root.as_ref().map(|root| root.path().to_path_buf()),
        service_socket: launch.service_socket.clone(),
        config: launch.config.clone(),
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
        Self::start_with_denial(launch, options, None).await
    }

    pub(super) async fn start_with_denial(
        launch: &Launch,
        options: &HostOptions,
        on_denied: Option<OnDenied>,
    ) -> Result<(Self, IncomingReceiver), StartError> {
        let group = Group::of(launch).await;
        match Self::start_in(group.clone(), launch, options, on_denied).await {
            Err(err) => Err(match group.exceeded().await {
                Some(what) => StartError::OutOfMemory(what),
                None => err,
            }),
            started => started,
        }
    }

    async fn start_in(
        group: Group,
        launch: &Launch,
        options: &HostOptions,
        on_denied: Option<OnDenied>,
    ) -> Result<(Self, IncomingReceiver), StartError> {
        let Some((program, args)) = launch.command.split_first() else {
            return Err(StartError::NoCommand);
        };
        ensure_data_dir(&launch.data_dir)?;
        let Spawn {
            mut command,
            sandbox,
            sites,
        } = spawn_command(launch, &group, program, args, on_denied)?;
        let mut child = command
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
        let mut sandbox_warning = launch
            .sandbox
            .is_none()
            .then(|| launch.unsandboxed_warning.clone())
            .flatten();
        if let Some(stderr) = child.stderr.take() {
            let mut stderr = BufReader::new(stderr);
            if let Some(sandbox) = &sandbox {
                // Dropping `child` on an error kills the process.
                sandbox_warning =
                    read_report(&mut stderr, sandbox, options.startup_timeout).await?;
            }
            let name = launch.name.clone();
            tokio::spawn(async move {
                let log = |line: std::fmt::Arguments<'_>| {
                    log::info!(target: "ruvi::plugin", "{name}: {line}");
                };
                log_error_lines(stderr, log).await;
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
        let params = initialize_params(launch);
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
                log::warn!("{}: unknown event `{event}` in `subscribe`", launch.name);
            } else if !may_subscribe {
                log::warn!(
                    "{}: `subscribe` to `{event}` needs editor-read",
                    launch.name
                );
            } else {
                subscribed.insert(event);
            }
        }
        let session = Self {
            conn: Arc::new(conn),
            child,
            subscribed,
            sandbox_warning: match (sandbox_warning, group.warning.clone()) {
                (Some(sandbox), Some(limits)) => Some(format!("{sandbox}; it {limits}")),
                (sandbox, limits) => sandbox.or(limits),
            },
            group,
            _sites: sites,
        };
        Ok((session, incoming))
    }

    /// Asks the plugin to finish (`shutdown`, then `exit`) and waits up to
    /// `timeout` for each step before killing the process.
    pub async fn shutdown(mut self, timeout: Duration) {
        let polite =
            tokio::time::timeout(timeout, self.conn.request(methods::SHUTDOWN, None)).await;
        if !matches!(polite, Ok(Ok(_))) {
            log::debug!(target: "ruvi::plugin", "shutdown not acknowledged");
        }
        let _ = self.conn.notify(methods::EXIT, None);
        if tokio::time::timeout(timeout, self.child.wait())
            .await
            .is_err()
        {
            log::warn!(target: "ruvi::plugin", "plugin did not exit, killing it");
            let _ = self.child.kill().await;
        }
    }

    /// Kills the process at once (it already broke the protocol or died).
    /// Returns what it did when it went over its memory.
    pub async fn kill(mut self) -> Option<String> {
        let _ = self.child.kill().await;
        self.group.exceeded().await
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use ruvi_core::sandbox::{REQUIRE_LANDLOCK_FLAG, SandboxLauncher};

    use super::*;

    #[test]
    fn ensure_data_dir_creates_and_tightens_permissions_to_0700() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let fresh = tmp.path().join("fresh");
        ensure_data_dir(&fresh).expect("create fresh data dir");
        let mode = std::fs::metadata(&fresh).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, DATA_DIR_MODE);

        let loose = tmp.path().join("loose");
        std::fs::create_dir(&loose).unwrap();
        std::fs::set_permissions(&loose, std::fs::Permissions::from_mode(0o755)).unwrap();
        ensure_data_dir(&loose).expect("tighten existing data dir");
        let mode = std::fs::metadata(&loose).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, DATA_DIR_MODE);
    }

    /// Landlock alone must be there unless the user said otherwise; inside
    /// bubblewrap the plugin is isolated without it.
    #[test]
    fn landlock_is_required_without_bubblewrap_or_the_opt_in() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let requires = |bubblewrap: bool, allow_unsandboxed: bool| {
            let launch = Launch {
                cwd: tmp.path().to_path_buf(),
                data_dir: tmp.path().join("data"),
                sandbox: Some(SandboxLauncher {
                    trampoline: PathBuf::from("/opt/ruvi"),
                    bubblewrap: bubblewrap.then(|| PathBuf::from("/usr/bin/bwrap")),
                    ..SandboxLauncher::default()
                }),
                allow_unsandboxed,
                ..Launch::default()
            };
            let group = Group::without(launch.limits);
            let spawn = spawn_command(&launch, &group, "/bin/sh", &[], None).expect("a command");
            let mut args = spawn.command.as_std().get_args();
            args.any(|arg| arg == REQUIRE_LANDLOCK_FLAG)
        };
        assert!(requires(false, false));
        assert!(!requires(false, true));
        assert!(!requires(true, false));
    }
}
