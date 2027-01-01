//! What a sandboxed plugin or agent may touch (`:help plugin-sandbox`).
//!
//! This module is pure: it builds a [`SandboxPolicy`] from a plugin's grants
//! and turns it into the arguments of the `ruvi --sandbox-exec` trampoline.
//! The trampoline (in the `ruvi` binary) is the only place that enforces the
//! policy; on Linux it uses Landlock, then `exec`s the plugin. Running the
//! policy in a fresh process keeps the editor free of `unsafe` `pre_exec`
//! hooks (decision 0005).
//!
//! When bubblewrap (`bwrap`) is installed, the trampoline itself runs inside
//! it (decision 0009): a new mount namespace that holds only the policy's
//! paths (so Unix sockets elsewhere, such as the D-Bus session bus and the
//! ssh agent, do not exist), a new network namespace (no TCP, UDP or
//! abstract sockets, only the site filter below), and the project's `.git`
//! read-only even with `project-write`. Landlock still applies inside,
//! and blocks creating Unix sockets everywhere unless `listen-local` grants
//! it on the plugin's data directory. No capability opens the project's
//! Git data for writing (decision 0072).
//!
//! The policy is an allow list. Everything not listed is denied:
//!
//! - `read`: read files and list directories.
//! - `write`: everything `read` allows, plus create, change and delete.
//! - `execute`: run the programs found there (the program itself, its
//!   dynamic loader and, for a script, its interpreter).
//!
//! There is never a network. A plugin with `sites` gets one way out, in
//! bubblewrap only: the Unix socket of Ruvi's site filter
//! ([`SandboxPolicy::site_filter`], decision 0057), which the trampoline
//! offers to the program as an HTTPS proxy on the loopback address.
//!
//! Paths that do not exist are skipped by the trampoline: an allow rule
//! that cannot be added only takes access away. A path that a plugin may
//! change must be the same file for the policy and for the trampoline
//! ([`Place`], decision 0065).

mod args;
mod bwrap;
#[cfg(target_os = "linux")]
mod bwrap_trial;
mod child;
mod folders;
mod git;
mod inside;
mod limits;
mod own_files;
mod places;
mod policy;
mod programs;
mod report;
mod service;
mod trusted;
mod untrusted;
mod way;

#[cfg(test)]
use std::ffi::{OsStr, OsString};
#[cfg(test)]
use std::path::{Path, PathBuf};

#[cfg(test)]
use crate::plugin_api::Capability;

pub use self::args::{ArgsError, SandboxedCommand};
pub use self::bwrap::{BUBBLEWRAP_ERROR_PREFIX, BUBBLEWRAP_PROGRAM, SandboxLauncher};
#[cfg(test)]
use self::bwrap::{
    BWRAP_BIND_TRY, BWRAP_DIE_WITH_PARENT, BWRAP_NEW_SESSION, BWRAP_RO_BIND_TRY, BWRAP_UNSHARE_ALL,
};
#[cfg(target_os = "linux")]
pub use self::bwrap_trial::{
    BubblewrapProblem, ServiceBubblewrap, follows_links, one_start_at_a_time,
};
pub use self::child::ChildRules;
#[cfg(target_os = "linux")]
pub use self::child::{
    BWRAP_BLOCK_FD, BWRAP_INFO_FD, ChildCommand, ChildSandbox, MAX_PATHS, NotGranted,
    ServiceGrants, Trampoline, TrampolineError, sign_of_life, starter_lives,
};
pub use self::git::GitDirs;
#[cfg(feature = "treesitter")]
pub(crate) use self::git::is_git_data;
pub use self::inside::{NotRead, read_inside};
pub use self::limits::{Limiter, Limits, Scope, limiter};
pub use self::own_files::OwnFiles;
pub use self::places::{Place, ProjectRoot, Refused};
pub use self::policy::{PluginSandbox, SandboxPolicy, check_grant};
#[cfg(feature = "treesitter")]
pub(crate) use self::programs::programs_in;
pub use self::programs::{find_program, find_user_program, script_interpreters, system_command};
pub use self::report::{
    ALLOW_UNSANDBOXED_KEY, ERROR_MARK, NETWORK_MIN_LANDLOCK_ABI, REPORT_PREFIX, ReportLine,
    SandboxReport, Unsandboxed, error_line, refuse_sites,
};
pub use self::service::{
    ServiceFolders, ServiceSandbox, ServiceSockets, SocketTooLong, service_project,
};
pub use self::trusted::find_system_program;
#[cfg(test)]
pub(crate) use self::untrusted::MAX_UNTRUSTED_BYTES;
pub use self::untrusted::{LastLink, open_plain, read_small};
pub(crate) use self::way::real_path_and_link;
pub(crate) use self::way::through_process;
pub use self::way::{Led, lead_plugin, metadata_without_links, open_without_links, real_path};

/// First argument that turns `ruvi` into the sandbox trampoline.
pub const SANDBOX_EXEC_FLAG: &str = "--sandbox-exec";
/// Trampoline option: a path the program may read.
pub const READ_FLAG: &str = "--read";
/// Trampoline option: a path the program may read and change.
pub const WRITE_FLAG: &str = "--write";
/// Trampoline option: a path and which file it must be ([`Place`]).
pub const PLACE_FLAG: &str = "--place";
/// Trampoline option: a path whose programs may be run.
pub const EXECUTE_FLAG: &str = "--execute";
/// Trampoline option: a path where the program may create local Unix sockets.
pub const LISTEN_LOCAL_FLAG: &str = "--listen-local";
/// Trampoline option: the socket of the site filter, the program's only way
/// to the internet.
pub const SITE_FILTER_FLAG: &str = "--site-filter";
/// First argument that turns `ruvi` into the bridge from a loopback port, its
/// standard input, to the site filter's socket. The trampoline starts it.
pub const SITE_BRIDGE_FLAG: &str = "--site-bridge";
/// Trampoline option: do not run the program on a kernel without Landlock.
pub const REQUIRE_LANDLOCK_FLAG: &str = "--require-landlock";
/// Trampoline option: the program is a plugin's service, which never runs
/// without Landlock.
pub const SERVICE_FLAG: &str = "--service";
/// Trampoline option: name of the plugin being launched (for refusal messages).
pub const PLUGIN_FLAG: &str = "--plugin";
/// Separates the trampoline options from the program and its arguments.
pub const PROGRAM_SEPARATOR: &str = "--";

/// The project's git directory: read-only even with `project-write` when
/// bubblewrap is used, so a plugin cannot plant hooks or `core.fsmonitor`
/// that git would run later outside the sandbox.
pub const GIT_DIR: &str = ".git";
/// Name of the private temporary directory inside the plugin's data
/// directory (`TMPDIR` points there; `/tmp` itself is not writable).
pub const PRIVATE_TMP_DIR: &str = ".ruvi-tmp";

/// System directories every sandboxed program may read: shared libraries,
/// configuration such as `/etc/ssl` and `/etc/resolv.conf`, and runtimes.
pub const SYSTEM_READ_DIRS: &[&str] = &[
    "/usr",
    "/lib",
    "/lib32",
    "/lib64",
    "/bin",
    "/sbin",
    "/etc",
    "/opt",
    "/nix/store",
];
/// Directories that hold the dynamic loader and shared libraries. The
/// kernel checks the execute right when it maps the loader of a program.
pub const LOADER_DIRS: &[&str] = &[
    "/lib",
    "/lib32",
    "/lib64",
    "/usr/lib",
    "/usr/lib32",
    "/usr/lib64",
    "/nix/store",
];
/// Directories of system programs, runnable with the `exec` grant.
pub const SYSTEM_EXEC_DIRS: &[&str] = &["/usr", "/bin", "/sbin", "/opt", "/nix/store"];
/// Devices every program may read.
pub const DEVICE_READ_PATHS: &[&str] = &["/dev/urandom", "/dev/random", "/dev/zero"];
/// Devices every program may write.
pub const DEVICE_WRITE_PATHS: &[&str] = &["/dev/null"];
/// The program's own `/proc` entry (resolved to its pid by the trampoline,
/// which keeps that pid when it runs the program). Other processes' `/proc`
/// entries, with their environment, stay hidden.
pub const PROC_SELF: &str = "/proc/self";
/// What `terminal-look` lets a plugin read under `$HOME`: the settings of the
/// terminals Ruvi knows, and the user's fonts with how they are chosen.
pub const HOME_LOOK_DIRS: [&str; 4] = [
    ".config/alacritty",
    ".config/fontconfig",
    ".local/share/fonts",
    ".fonts",
];
/// Toolchain directories under `$HOME` readable and runnable with the `exec`
/// grant, so agents can build (`cargo` is a `rustup` proxy that reads both).
/// Not all of `.cargo`: its `credentials.toml` and `config.toml` can hold
/// registry tokens.
pub const HOME_TOOLCHAIN_DIRS: &[&str] =
    &[".cargo/bin", ".cargo/registry", ".cargo/git", ".rustup"];

#[cfg(test)]
#[path = "../sandbox_tests.rs"]
mod tests;
