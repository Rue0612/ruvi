//! `ruvi --services`: the one process of each user that manages the services
//! of plugins, outside any sandbox (decision 0067). It starts each service in
//! a sandbox of its own, and never in any other way (decision 0071).
//!
//! A window of Ruvi is a connection to its socket. The first thing on it is
//! one line of JSON each way ([`Hello`], [`Answer`]), and the process ends when
//! the last connection has closed and no service is at work. The system closes
//! the connection of a window that crashed too. What a window asks goes on a
//! connection of its own ([`request`]).
//!
//! [`place`] says where the sockets and the lock are, [`server`] is the
//! process, [`answer`] does what the windows ask, [`work`] looks after one
//! service, [`internet`] is its way to its sites and [`table`] knows them all. [`window`] and [`asking`] are the side
//! of the editor.

#[cfg(target_os = "linux")]
mod answer;
#[cfg(target_os = "linux")]
mod arrivals;
#[cfg(target_os = "linux")]
mod asking;
#[cfg(target_os = "linux")]
mod internet;
#[cfg(target_os = "linux")]
mod peer;
#[cfg(target_os = "linux")]
mod place;
#[cfg(target_os = "linux")]
mod program;
#[cfg(target_os = "linux")]
mod request;
#[cfg(target_os = "linux")]
mod server;
#[cfg(target_os = "linux")]
mod table;
#[cfg(target_os = "linux")]
mod tray;
#[cfg(target_os = "linux")]
mod window;
#[cfg(target_os = "linux")]
mod work;

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[cfg(not(target_os = "linux"))]
use ruvi_core::sandbox::ProjectRoot;
use ruvi_protocols::plugin::ServiceStartResult;

use crate::config::XdgPaths;

/// Names and values of variables.
type Env = Vec<(OsString, OsString)>;

#[cfg(target_os = "linux")]
pub use window::ServicesProcess;
#[cfg(all(test, target_os = "linux"))]
pub(crate) use window::tests;

/// What came of asking for a service.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Started {
    /// The answer to the plugin.
    #[serde(flatten)]
    pub result: ServiceStartResult,
    /// Why the one before it ended, after its name, when the user should know.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub told: Option<String>,
}

/// First argument that selects this mode.
pub const SERVICES_FLAG: &str = "--services";
/// Exit status when it cannot run.
const FAILURE_EXIT: i32 = 125;
/// What both sides speak after the hello. A change that an older side would
/// not understand gets the next number.
#[cfg(target_os = "linux")]
const PROTOCOL: u32 = 1;
/// The most a line may be: the longest path, every byte of it escaped.
#[cfg(target_os = "linux")]
const MAX_HELLO_BYTES: usize = 32 * 1024;

/// Major, minor and patch version, which compare in that order.
#[cfg(target_os = "linux")]
type Version = [u64; 3];

/// Who speaks. The two sides can be of different versions, so these fields
/// never change.
#[cfg(target_os = "linux")]
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
struct Speaker {
    protocol: u32,
    version: Version,
}

#[cfg(target_os = "linux")]
impl Speaker {
    /// This Ruvi.
    fn this() -> Self {
        let part = |text: &str| text.parse().unwrap_or_default();
        Self {
            protocol: PROTOCOL,
            version: [
                part(env!("CARGO_PKG_VERSION_MAJOR")),
                part(env!("CARGO_PKG_VERSION_MINOR")),
                part(env!("CARGO_PKG_VERSION_PATCH")),
            ],
        }
    }

    fn is_newer_than(self, other: Self) -> bool {
        (self.protocol, self.version) > (other.protocol, other.version)
    }

    fn version_text(self) -> String {
        let [major, minor, patch] = self.version;
        format!("{major}.{minor}.{patch}")
    }
}

/// The first line of a window. Every protocol has the fields of [`Greeting`];
/// the others can change with it.
#[cfg(target_os = "linux")]
#[derive(Debug, Serialize, Deserialize)]
struct Hello {
    #[serde(flatten)]
    greeting: Greeting,
    /// Its config directory, which must be the one of the process too:
    /// `config.toml` says what plugins may do.
    config: PathBuf,
}

/// The start of a hello, which never changes either.
#[cfg(target_os = "linux")]
#[derive(Debug, Serialize, Deserialize)]
struct Greeting {
    #[serde(flatten)]
    speaker: Speaker,
    /// What the file beside the socket says. A plugin without bubblewrap can
    /// connect to the socket, but it can't read that file.
    key: String,
    /// Whether the window will start a process if this one gives way.
    starts: bool,
}

/// The first line of the process.
#[cfg(target_os = "linux")]
#[derive(Debug, Serialize, Deserialize)]
struct Answer {
    #[serde(flatten)]
    speaker: Speaker,
    state: State,
    /// The config directory of the process, with [`State::OtherConfig`].
    #[serde(skip_serializing_if = "Option::is_none")]
    config: Option<PathBuf>,
}

/// What becomes of a window that said hello.
#[cfg(target_os = "linux")]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum State {
    /// The process serves it while the connection is open.
    Ready,
    /// The process ends now, so that the newer Ruvi of the window can start
    /// its own.
    Retiring,
    /// They don't speak the same protocol, and the process stays.
    Incompatible,
    /// The window has another config directory.
    OtherConfig,
}

/// Runs the process until it has nothing left to do. Returns the exit code.
///
/// It takes no arguments: in a hostile project `ruvi *` can put file names
/// here.
#[must_use]
pub fn run(mut args: impl Iterator<Item = OsString>) -> i32 {
    let done = if args.next().is_some() {
        Err("it takes no arguments".to_owned())
    } else {
        run_here()
    };
    match done {
        Ok(()) => 0,
        Err(err) => {
            eprintln!("ruvi {SERVICES_FLAG}: {err}");
            FAILURE_EXIT
        }
    }
}

#[cfg(target_os = "linux")]
fn run_here() -> Result<(), String> {
    server::run()
}

#[cfg(not(target_os = "linux"))]
fn run_here() -> Result<(), String> {
    Err(UNSUPPORTED.to_owned())
}

/// The folders where the sockets of services can be.
#[must_use]
pub(crate) fn socket_folders(paths: &XdgPaths) -> Vec<PathBuf> {
    #[cfg(target_os = "linux")]
    return place::socket_dirs(paths, place::runtime_dir());
    #[cfg(not(target_os = "linux"))]
    {
        let _ = paths;
        Vec::new()
    }
}

/// Whether a plugin that may read `root` would find the socket there. A folder
/// that is mounted read-only doesn't stop a program from connecting.
#[must_use]
pub fn is_reached_from(root: &Path, paths: &XdgPaths) -> bool {
    #[cfg(target_os = "linux")]
    return place::socket_dirs(paths, place::runtime_dir())
        .iter()
        .any(|dir| place::holds(root, dir));
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (root, paths);
        false
    }
}

/// Said where Ruvi has no sandbox to run a service in.
#[cfg(not(target_os = "linux"))]
const UNSUPPORTED: &str = "services are not available on this system";

/// The window's side where there are no services.
#[cfg(not(target_os = "linux"))]
#[derive(Clone, Debug)]
pub struct ServicesProcess;

#[cfg(not(target_os = "linux"))]
impl ServicesProcess {
    /// See the Linux version.
    #[must_use]
    pub fn new(_paths: XdgPaths) -> Self {
        Self
    }

    /// Always fails.
    ///
    /// # Errors
    /// That this system has no services.
    pub fn start(&self) -> Result<(), String> {
        Err(UNSUPPORTED.to_owned())
    }

    /// There is nothing to join.
    pub fn join(&self) {}

    /// Always fails.
    ///
    /// # Errors
    /// That this system has no services.
    pub fn run(&self, _plugin: &str, _opened: &ProjectRoot, _env: Env) -> Result<Started, String> {
        Err(UNSUPPORTED.to_owned())
    }

    /// There is nothing to end.
    ///
    /// # Errors
    /// Never.
    pub fn hold(&self, _plugin: &str) -> Result<(), String> {
        Ok(())
    }

    /// There is none.
    #[must_use]
    pub fn client_socket(&self, _plugin: &str, _opened: &ProjectRoot) -> Option<PathBuf> {
        None
    }
}
