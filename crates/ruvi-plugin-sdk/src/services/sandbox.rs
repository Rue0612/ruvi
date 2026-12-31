//! The request for a sandbox and its answers.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::SignInListen;

/// First line of a connection from a service.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "method", content = "params", deny_unknown_fields)]
pub enum ServiceRequest {
    /// Run a program in a sandbox of its own. The connection stands for the
    /// sandbox: when the service closes it, or its writing half, everything
    /// in the sandbox ends.
    #[serde(rename = "sandbox/run")]
    Run(Box<SandboxRequest>),
    /// Open a port of the computer for the browser's answer of a sign-in.
    /// The connection stands for the port: closing it closes the port.
    #[serde(rename = "sign-in/listen")]
    SignIn(SignInListen),
    /// Hand over every connection of the plugin's windows, each beside a
    /// [`ServiceEvent::Connection`]. It also says that the service is ready.
    ///
    /// It counts once for each start of the service. The service closes its
    /// writing half when it ends: then nobody can connect any more, and Ruvi
    /// closes too once it handed over the last one. Ruvi closes first when the
    /// service has to end.
    #[serde(rename = "connections/take")]
    TakeConnections,
    /// The service is at work, such as on a task of an agent, for as long as
    /// this connection is open. Ruvi shows it beside the project.
    #[serde(rename = "service/work")]
    Work {},
}

/// What Ruvi says after [`ServiceRequest::TakeConnections`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "method", content = "params")]
pub enum ServiceEvent {
    /// A window connected. The open file beside this line is the connection,
    /// and Ruvi doesn't read it.
    #[serde(rename = "connection")]
    Connection,
}

/// What Ruvi answers to [`ServiceRequest::Run`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "method", content = "params")]
pub enum SandboxAnswer {
    /// The sandbox is being made. Its end is one [`Self::Ended`] or
    /// [`Self::Failed`].
    #[serde(rename = "sandbox/started")]
    Started {},
    /// Nothing was started.
    #[serde(rename = "sandbox/refused")]
    Refused {
        /// What was asked for that the service may not have, or what failed.
        reason: String,
    },
    /// The program ended, and so did every process it left behind.
    #[serde(rename = "sandbox/ended")]
    Ended {
        /// Its exit code, or 128 plus the signal that ended it.
        code: i32,
    },
    /// The program never ran, and nothing is left of the sandbox. Also when it
    /// was ended before its program started.
    #[serde(rename = "sandbox/failed")]
    Failed {
        /// What failed. Never the program's own words, but it can hold text
        /// from the request: clean it before it goes to a screen.
        reason: String,
    },
}

/// A program and everything it may touch. It never gets more than the
/// service itself has: a path outside that is an error, not a gap.
///
/// Every path is absolute, without `.` or `..`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SandboxRequest {
    /// Program to run: a path, or a name looked up on `PATH` in `env`.
    pub program: String,
    /// Its arguments.
    #[serde(default)]
    pub args: Vec<String>,
    /// Its whole environment.
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    /// Folder it starts in.
    pub working_dir: PathBuf,
    /// Paths it may read. One that doesn't exist is skipped here, in `write`
    /// and in `execute`.
    #[serde(default)]
    pub read: Vec<PathBuf>,
    /// Paths it may read and change.
    #[serde(default)]
    pub write: Vec<PathBuf>,
    /// Paths whose programs it may run.
    #[serde(default)]
    pub execute: Vec<PathBuf>,
    /// Folders in `write` where it may also create Unix sockets.
    #[serde(default)]
    pub sockets: Vec<PathBuf>,
    /// What it sees somewhere else than where it is, on top of the lists
    /// above. A path in those lists that is at or in a mount's `dest` means
    /// what is mounted there.
    #[serde(default)]
    pub mounts: Vec<Mount>,
    /// It may use TCP between its own processes. There is never another
    /// network.
    #[serde(default)]
    pub loopback: bool,
    /// It may open terminals: those of its own sandbox, which nobody outside
    /// sees, and never one of the computer. A Ruvi from before this option
    /// only accepts requests without it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub terminals: bool,
    /// Resource limits of each of its processes.
    #[serde(default)]
    pub limits: Limits,
    /// Whether the first open file sent beside the request is its standard
    /// input. Otherwise it reads nothing.
    #[serde(default)]
    pub stdin: bool,
    /// Whether the next open file is its standard output.
    #[serde(default)]
    pub stdout: bool,
    /// Whether the next open file is its standard error.
    #[serde(default)]
    pub stderr: bool,
}

/// One entry of [`SandboxRequest::mounts`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Mount {
    /// What to show: a path the service has, which must exist, or
    /// `/dev/null`, which covers a file. Without it, `dest` is an empty
    /// folder, whatever else is mounted in it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<PathBuf>,
    /// Where the program sees it.
    pub dest: PathBuf,
    /// Whether the program may change it, if `write` has it too.
    #[serde(default)]
    pub write: bool,
}

/// Resource limits; a missing one stays as Ruvi has it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Limits {
    /// Processor time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_seconds: Option<u64>,
    /// Size of a file it writes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_bytes: Option<u64>,
    /// Files open at once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open_files: Option<u64>,
    /// Address space.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub address_space_bytes: Option<u64>,
    /// How far it steps back when others want the processor too: 0 for not at
    /// all, up to 19. It never gets ahead of anything. A Ruvi from before this
    /// option only accepts requests without it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nice: Option<u8>,
}
