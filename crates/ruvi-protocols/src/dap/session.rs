//! One debug session: starts `codelldb` and a program under it, sets
//! breakpoints, steps, and reads the stack and the variables.
//!
//! A session starts only in a folder the user trusted, and never on a
//! plugin's files (decision 0035): debugging runs the project's code.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use thiserror::Error;
use tokio::io::{AsyncRead, AsyncWrite, BufReader};
use tokio::process::{Child, ChildStderr, Command};

use super::connection::{Connection, EventReceiver, RequestError};
use super::evaluate::ApprovedExpression;
use super::message::Event;
use super::types::{
    Breakpoint, Evaluated, Launch, NewCapabilities, Scope, SourceBreakpoint, StackFrame, Thread,
    Variable,
};
use crate::error_lines::log_error_lines;
use crate::lsp::WorkspaceTrust;

/// How long the adapter may take to answer `initialize`.
pub const INITIALIZE_TIMEOUT: Duration = Duration::from_secs(30);

/// How long [`Session::stop`] waits for each step before killing the adapter.
pub const STOP_TIMEOUT: Duration = Duration::from_secs(2);

/// The adapter's name for a stop at the start of a Rust panic.
const RUST_PANIC: &str = "rust_panic";

/// Why a session did not start.
#[derive(Debug, Error)]
pub enum StartError {
    /// The user has not trusted this folder.
    #[error("{0} is not a trusted folder")]
    Untrusted(PathBuf),
    /// A plugin can write there, so nothing in it may run.
    #[error("{0} belongs to a plugin, so it can't be debugged")]
    OffLimits(PathBuf),
    /// The adapter could not be launched.
    #[error("could not start {program}: {source}")]
    Spawn {
        /// The adapter's executable.
        program: PathBuf,
        /// OS error.
        source: std::io::Error,
    },
    /// No answer to `initialize`.
    #[error("the debugger did not answer after {0:?}")]
    Timeout(Duration),
    /// The adapter refused a step of the start.
    #[error(transparent)]
    Request(#[from] RequestError),
}

/// The breakpoints of one file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileBreakpoints {
    /// The file.
    pub path: PathBuf,
    /// All of its breakpoints.
    pub breakpoints: Vec<SourceBreakpoint>,
}

/// The events of a session, in order. Ends with the adapter.
#[derive(Debug)]
pub struct SessionEvents {
    /// Those that came during the start.
    early: VecDeque<Event>,
    later: EventReceiver,
}

impl SessionEvents {
    /// Those that came during the start, which [`Self::recv`] then leaves
    /// out.
    pub(super) fn take_early(&mut self) -> VecDeque<Event> {
        std::mem::take(&mut self.early)
    }

    /// The next event, or `None` once the adapter is gone.
    pub async fn recv(&mut self) -> Option<Event> {
        match self.early.pop_front() {
            Some(event) => Some(event),
            None => self.later.recv().await,
        }
    }
}

/// A session that just started.
#[derive(Debug)]
pub struct Started {
    /// The session.
    pub session: Session,
    /// Its events, from the first one.
    pub events: SessionEvents,
    /// What the adapter made of each file's breakpoints, in the order they
    /// were given. It can move one to another line.
    pub breakpoints: Vec<Vec<Breakpoint>>,
}

/// How a stopped thread goes on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Until the next breakpoint.
    Continue,
    /// To the next line, over calls.
    Over,
    /// Into the call.
    Into,
    /// Until the function returns.
    Out,
}

impl Step {
    const fn command(self) -> &'static str {
        match self {
            Self::Continue => "continue",
            Self::Over => "next",
            Self::Into => "stepIn",
            Self::Out => "stepOut",
        }
    }
}

/// A program being debugged. Dropping it kills the adapter.
#[derive(Debug)]
pub struct Session {
    connection: Connection,
    child: Option<Child>,
}

impl Session {
    /// Starts `adapter` (an absolute path) and `launch.program` under it,
    /// with every breakpoint set before the program runs.
    ///
    /// Must run inside a tokio runtime. Drop the future to give up.
    ///
    /// # Errors
    ///
    /// See [`StartError`]. Without trust, nothing was started.
    pub async fn start(
        adapter: &Path,
        launch: &Launch,
        files: &[FileBreakpoints],
        trust: &dyn WorkspaceTrust,
    ) -> Result<Started, StartError> {
        check_trust(launch, trust)?;
        let spawn_error = |source| StartError::Spawn {
            program: adapter.to_path_buf(),
            source,
        };
        let mut command = Command::new(adapter);
        // Not in the project: the adapter's Python could load files from it.
        if let Some(home) = adapter.parent() {
            command.current_dir(home);
        }
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(spawn_error)?;
        let missing = || spawn_error(std::io::Error::other("missing stdio pipe"));
        let stdin = child.stdin.take().ok_or_else(missing)?;
        let stdout = child.stdout.take().ok_or_else(missing)?;
        if let Some(stderr) = child.stderr.take() {
            tokio::spawn(log_errors(stderr));
        }
        let mut started = Self::handshake(stdout, stdin, launch, files).await?;
        started.session.child = Some(child);
        Ok(started)
    }

    /// The start of a session with an adapter that already runs.
    pub(super) async fn handshake<R, W>(
        reader: R,
        writer: W,
        launch: &Launch,
        files: &[FileBreakpoints],
    ) -> Result<Started, StartError>
    where
        R: AsyncRead + Unpin + Send + 'static,
        W: AsyncWrite + Unpin + Send + 'static,
    {
        let (connection, mut later) = Connection::start(reader, writer);
        let session = Self {
            connection,
            child: None,
        };
        tokio::time::timeout(
            INITIALIZE_TIMEOUT,
            session.send("initialize", &initialize_arguments()),
        )
        .await
        .map_err(|_| StartError::Timeout(INITIALIZE_TIMEOUT))??;

        // The answer to `launch` comes last, unless the launch fails early.
        let arguments = launch_arguments(launch)?;
        let launched = session.connection.request("launch", Some(&arguments))?;
        let mut launched = std::pin::pin!(launched.wait());
        let mut early = VecDeque::new();
        let mut answered = false;
        let mut stops_on_panic = false;
        loop {
            tokio::select! {
                biased;
                event = later.recv() => match event {
                    Some(event) if event.name == "initialized" => break,
                    // Known once the adapter reads the program's language.
                    Some(event) if event.name == "capabilities" => {
                        stops_on_panic |= NewCapabilities::read(&event.body).stops_on(RUST_PANIC);
                    }
                    Some(event) => early.push_back(event),
                    None => return Err(RequestError::Closed.into()),
                },
                answer = &mut launched, if !answered => {
                    answer?;
                    answered = true;
                }
            }
        }
        let mut breakpoints = Vec::with_capacity(files.len());
        for file in files {
            let placed = session.set_breakpoints(&file.path, &file.breakpoints);
            breakpoints.push(placed.await?);
        }
        if stops_on_panic {
            let filters = json!({"filters": [RUST_PANIC]});
            session.send("setExceptionBreakpoints", &filters).await?;
        }
        session.send("configurationDone", &json!({})).await?;
        if !answered {
            launched.await?;
        }
        Ok(Started {
            session,
            events: SessionEvents { early, later },
            breakpoints,
        })
    }

    /// Replaces all breakpoints of `path`. The answer has one entry for each,
    /// in the same order.
    ///
    /// # Errors
    ///
    /// See [`RequestError`].
    pub async fn set_breakpoints(
        &self,
        path: &Path,
        breakpoints: &[SourceBreakpoint],
    ) -> Result<Vec<Breakpoint>, RequestError> {
        #[derive(Deserialize)]
        struct Body {
            breakpoints: Vec<Breakpoint>,
        }
        let path = utf8(path)?;
        let arguments = json!({"source": {"path": path}, "breakpoints": breakpoints});
        let body: Body = self.ask("setBreakpoints", &arguments).await?;
        Ok(body.breakpoints)
    }

    /// Lets a stopped thread go on. A `stopped` event tells where it stops.
    ///
    /// # Errors
    ///
    /// See [`RequestError`].
    pub async fn step(&self, thread_id: i64, step: Step) -> Result<(), RequestError> {
        self.send(step.command(), &json!({"threadId": thread_id}))
            .await
    }

    /// Stops the running program. A `stopped` event tells where.
    ///
    /// # Errors
    ///
    /// See [`RequestError`].
    pub async fn pause(&self, thread_id: i64) -> Result<(), RequestError> {
        self.send("pause", &json!({"threadId": thread_id})).await
    }

    /// The program's threads.
    ///
    /// # Errors
    ///
    /// See [`RequestError`].
    pub async fn threads(&self) -> Result<Vec<Thread>, RequestError> {
        #[derive(Deserialize)]
        struct Body {
            threads: Vec<Thread>,
        }
        let body: Body = self.ask("threads", &json!({})).await?;
        Ok(body.threads)
    }

    /// At most `levels` calls of a stopped thread, innermost first.
    ///
    /// # Errors
    ///
    /// See [`RequestError`].
    pub async fn stack(
        &self,
        thread_id: i64,
        levels: u32,
    ) -> Result<Vec<StackFrame>, RequestError> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Body {
            stack_frames: Vec<StackFrame>,
        }
        let arguments = json!({"threadId": thread_id, "levels": levels});
        let body: Body = self.ask("stackTrace", &arguments).await?;
        Ok(body.stack_frames)
    }

    /// The groups of variables of a frame.
    ///
    /// # Errors
    ///
    /// See [`RequestError`].
    pub async fn scopes(&self, frame_id: i64) -> Result<Vec<Scope>, RequestError> {
        #[derive(Deserialize)]
        struct Body {
            scopes: Vec<Scope>,
        }
        let body: Body = self.ask("scopes", &json!({"frameId": frame_id})).await?;
        Ok(body.scopes)
    }

    /// The variables of a scope, or the parts of a variable.
    ///
    /// # Errors
    ///
    /// See [`RequestError`].
    pub async fn variables(&self, reference: i64) -> Result<Vec<Variable>, RequestError> {
        #[derive(Deserialize)]
        struct Body {
            variables: Vec<Variable>,
        }
        let arguments = json!({"variablesReference": reference});
        let body: Body = self.ask("variables", &arguments).await?;
        Ok(body.variables)
    }

    /// Runs an expression that the user approved.
    ///
    /// # Errors
    ///
    /// See [`RequestError`].
    pub async fn evaluate(
        &self,
        expression: ApprovedExpression,
    ) -> Result<Evaluated, RequestError> {
        let arguments = json!({
            "expression": expression.text(),
            "frameId": expression.frame_id(),
            // Not "repl", where the text could also be a debugger command.
            "context": "watch",
        });
        self.ask("evaluate", &arguments).await
    }

    /// Ends the program and the adapter, by force if they take too long.
    pub async fn stop(mut self) {
        let arguments = json!({"terminateDebuggee": true});
        let _ = tokio::time::timeout(STOP_TIMEOUT, self.send("disconnect", &arguments)).await;
        let Self { connection, child } = &mut self;
        connection.close();
        if let Some(child) = child
            && tokio::time::timeout(STOP_TIMEOUT, child.wait())
                .await
                .is_err()
        {
            let _ = child.kill().await;
        }
    }

    async fn send(&self, command: &str, arguments: &Value) -> Result<(), RequestError> {
        self.connection
            .request(command, Some(arguments))?
            .wait()
            .await
            .map(drop)
    }

    async fn ask<T: DeserializeOwned>(
        &self,
        command: &str,
        arguments: &Value,
    ) -> Result<T, RequestError> {
        let body = self
            .connection
            .request(command, Some(arguments))?
            .wait()
            .await?;
        serde_json::from_value(body).map_err(|err| RequestError::Decode(err.to_string()))
    }
}

/// Refuses a launch in a folder that is not trusted, or with any part of it in
/// a folder where plugins write. The program itself may be outside the
/// project: Cargo can build into a shared folder.
fn check_trust(launch: &Launch, trust: &dyn WorkspaceTrust) -> Result<(), StartError> {
    for path in [&launch.root, &launch.program, &launch.cwd] {
        if trust.is_off_limits(path) {
            return Err(StartError::OffLimits(path.clone()));
        }
    }
    if trust.is_trusted(&launch.root) {
        Ok(())
    } else {
        Err(StartError::Untrusted(launch.root.clone()))
    }
}

fn utf8(path: &Path) -> Result<&str, RequestError> {
    path.to_str()
        .ok_or_else(|| RequestError::Encode(format!("{} is not valid UTF-8", path.display())))
}

/// Announces no optional feature, so the adapter has nothing to ask back.
fn initialize_arguments() -> Value {
    json!({
        "clientID": "ruvi",
        "clientName": "Ruvi",
        "adapterID": "codelldb",
        "pathFormat": "path",
        "linesStartAt1": true,
        "columnsStartAt1": true,
    })
}

fn launch_arguments(launch: &Launch) -> Result<Value, RequestError> {
    Ok(json!({
        "program": utf8(&launch.program)?,
        "args": launch.args,
        "env": launch.env,
        "cwd": utf8(&launch.cwd)?,
        "relativePathBase": utf8(&launch.root)?,
        // The program's output comes as events; it gets no terminal.
        "terminal": "console",
        // Shows a `String` or a `Vec` as Rust does. The adapter reads how
        // from the user's Rust, which `rustc` finds.
        "sourceLanguages": ["rust"],
    }))
}

async fn log_errors(stderr: ChildStderr) {
    let log = |line: std::fmt::Arguments<'_>| log::debug!("codelldb stderr: {line}");
    log_error_lines(BufReader::new(stderr), log).await;
}
