//! A sandbox that a plugin's service asks for (decision 0068).
//!
//! A sandboxed program can't make another sandbox, so a service asks Ruvi,
//! outside, for one beside its own. [`ServiceGrants`] is what the service has,
//! and [`ServiceGrants::plan`] turns a request into a [`ChildSandbox`] that
//! has no more than that, or refuses it. [`ChildSandbox::command`] is its
//! bubblewrap command line.
//!
//! The service is hostile: it may send any request and change its own
//! folders at any time, also while its sandbox is being made.
//!
//! - A path is resolved, checked where it really is, opened without
//!   following a link, and mounted by that open file. What the service puts at
//!   the path later doesn't matter.
//! - A path is compared with the grants before the disk is read, and every
//!   refusal reads the same, so the answers don't tell what exists elsewhere.
//! - A link in a writable folder can lead a mount to another place *inside*
//!   the new sandbox. So the system's folders, `/proc`, `/dev` and the
//!   trampoline are mounted after everything the service asked for: nothing
//!   of the service's runs before Landlock and the system call filter apply.

mod args;
#[cfg(target_os = "linux")]
mod command;
#[cfg(target_os = "linux")]
mod grants;
#[cfg(target_os = "linux")]
mod plan;

pub(super) use self::args::CHILD_FLAG;
pub use self::args::ChildRules;
#[cfg(target_os = "linux")]
pub(super) use self::command::BWRAP_RO_BIND_FD;
#[cfg(target_os = "linux")]
pub use self::command::{
    BWRAP_BLOCK_FD, BWRAP_INFO_FD, ChildCommand, Trampoline, TrampolineError, sign_of_life,
    starter_lives,
};
#[cfg(target_os = "linux")]
pub use self::grants::{NotGranted, ServiceGrants};
#[cfg(target_os = "linux")]
pub use self::plan::{ChildSandbox, MAX_PATHS};

/// The folder that holds only the trampoline, inside a service's sandboxes.
#[cfg(target_os = "linux")]
const TRAMPOLINE_DIR: &str = "/.ruvi-sandbox";
/// The trampoline there.
#[cfg(target_os = "linux")]
const TRAMPOLINE: &str = "/.ruvi-sandbox/ruvi";
