//! `ruvi --service-exec program args`: turns itself into a plugin's service.
//!
//! It leaves the terminal and the session of the Ruvi that started it, so that
//! closing either doesn't end it, and then becomes the program. A process of
//! its own does this to keep the editor free of `unsafe` `pre_exec` hooks.

use std::ffi::OsString;
use std::path::Path;

/// First argument that selects this mode.
pub const SERVICE_EXEC_FLAG: &str = "--service-exec";
/// Exit status when the program cannot run.
pub const SERVICE_FAILURE_EXIT: i32 = 125;

/// Becomes the program that `args` name. Returns only on failure, with the
/// exit code.
///
/// Only a full path runs, which is what Ruvi passes. In a hostile project
/// `ruvi *` can put file names here, and those are never full paths.
pub fn run(args: impl IntoIterator<Item = OsString>) -> i32 {
    let mut args = args.into_iter();
    let program = args.next().unwrap_or_default();
    let err = if Path::new(&program).is_absolute() {
        become_service(&program, args)
    } else {
        std::io::Error::other("not a full path")
    };
    eprintln!("cannot run {}: {err}", program.to_string_lossy());
    SERVICE_FAILURE_EXIT
}

#[cfg(unix)]
fn become_service(program: &OsString, args: impl Iterator<Item = OsString>) -> std::io::Error {
    use std::os::unix::process::CommandExt as _;
    if let Err(err) = rustix::process::setsid() {
        return err.into();
    }
    std::process::Command::new(program).args(args).exec()
}

#[cfg(not(unix))]
fn become_service(_program: &OsString, _args: impl Iterator<Item = OsString>) -> std::io::Error {
    std::io::ErrorKind::Unsupported.into()
}
