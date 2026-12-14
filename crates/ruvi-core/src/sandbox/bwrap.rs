//! Bubblewrap (`bwrap`) outer sandbox layer and launcher command construction.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use super::{PROGRAM_SEPARATOR, SANDBOX_EXEC_FLAG, SandboxPolicy, find_program};

/// Program name of bubblewrap, looked up on `$PATH`. Ruvi never installs
/// it (`:help plugin-sandbox`).
pub const BUBBLEWRAP_PROGRAM: &str = "bwrap";
/// Prefix of the error lines bubblewrap writes on stderr when it cannot set
/// up the namespaces.
pub const BUBBLEWRAP_ERROR_PREFIX: &str = "bwrap: ";

/// bubblewrap: new user, IPC, PID, network, UTS and cgroup namespaces.
pub(super) const BWRAP_UNSHARE_ALL: &str = "--unshare-all";
/// bubblewrap: keep the host network (the `network` grant).
pub(super) const BWRAP_SHARE_NET: &str = "--share-net";
/// bubblewrap: kill the sandbox when Ruvi dies.
pub(super) const BWRAP_DIE_WITH_PARENT: &str = "--die-with-parent";
/// bubblewrap: new session, so the plugin cannot inject input into a
/// terminal (`TIOCSTI`).
pub(super) const BWRAP_NEW_SESSION: &str = "--new-session";
/// bubblewrap: a minimal `/dev` (`null`, `zero`, `random`, `urandom`...).
const BWRAP_DEV: &str = "--dev";
/// bubblewrap: a `/proc` for the new PID namespace.
const BWRAP_PROC: &str = "--proc";
/// bubblewrap: read-only bind of a path, skipped when it does not exist.
pub(super) const BWRAP_RO_BIND_TRY: &str = "--ro-bind-try";
/// bubblewrap: read-only bind of an existing host path (used with `/dev/null`
/// to mask missing protected files).
pub(super) const BWRAP_RO_BIND: &str = "--ro-bind";
/// bubblewrap: read-write bind of a path, skipped when it does not exist.
pub(super) const BWRAP_BIND_TRY: &str = "--bind-try";
/// bubblewrap: mount a fresh empty tmpfs at a directory.
pub(super) const BWRAP_TMPFS: &str = "--tmpfs";
/// bubblewrap: remount a mountpoint read-only.
pub(super) const BWRAP_REMOUNT_RO: &str = "--remount-ro";
/// Where bubblewrap mounts its own `/dev`.
const DEV_DIR: &str = "/dev";
/// Host null device used as an empty read-only mask for missing protected
/// files.
pub(super) const DEV_NULL: &str = "/dev/null";
/// Where bubblewrap mounts its own `/proc`.
const PROC_DIR: &str = "/proc";

/// How a sandboxed program is started: through the `ruvi` trampoline, and
/// inside bubblewrap when it is installed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SandboxLauncher {
    /// The `ruvi` executable run as `ruvi --sandbox-exec <rules> -- ...`.
    pub trampoline: PathBuf,
    /// The `bwrap` executable, when installed.
    pub bubblewrap: Option<PathBuf>,
}

impl SandboxLauncher {
    /// A launcher for `trampoline` that uses bubblewrap when `path_var`
    /// has it.
    #[must_use]
    pub fn new(trampoline: PathBuf, path_var: Option<&OsStr>) -> Self {
        let bubblewrap = find_program(BUBBLEWRAP_PROGRAM, Path::new("/"), path_var);
        Self {
            trampoline,
            bubblewrap,
        }
    }

    /// The command line that runs `program` under `policy`: the executable
    /// first, then its arguments. The caller appends the program's own
    /// arguments.
    #[must_use]
    pub fn command_line(&self, policy: &SandboxPolicy, program: &Path) -> Vec<OsString> {
        let mut line = Vec::new();
        if let Some(bwrap) = &self.bubblewrap {
            line.push(bwrap.as_os_str().to_owned());
            line.extend(policy.bubblewrap_args(&self.trampoline));
        }
        line.push(self.trampoline.as_os_str().to_owned());
        line.push(OsString::from(SANDBOX_EXEC_FLAG));
        line.extend(policy.to_args());
        line.push(program.as_os_str().to_owned());
        line
    }
}

/// How a path is mounted inside bubblewrap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Bind {
    ReadOnly,
    ReadWrite,
    EmptyReadOnlyDir,
    EmptyReadOnlyFile,
}

impl SandboxPolicy {
    /// The bubblewrap options that build this policy's world, ending with
    /// `--` (the trampoline command follows). Only the policy's paths
    /// exist inside: read and execute paths read-only (unless a bound path
    /// already holds them), write and `listen-local` paths read-write,
    /// protected paths read-only on top, and missing protected dirs/files
    /// masked with empty read-only mounts. Parents are mounted before what
    /// they contain, so a deeper bind always wins. `/dev` and `/proc` are
    /// bubblewrap's own.
    #[must_use]
    pub fn bubblewrap_args(&self, trampoline: &Path) -> Vec<OsString> {
        let mut args: Vec<OsString> = [BWRAP_UNSHARE_ALL, BWRAP_DIE_WITH_PARENT, BWRAP_NEW_SESSION]
            .map(OsString::from)
            .to_vec();
        if self.network {
            args.push(OsString::from(BWRAP_SHARE_NET));
        }
        for (flag, dir) in [(BWRAP_DEV, DEV_DIR), (BWRAP_PROC, PROC_DIR)] {
            args.extend([flag, dir].map(OsString::from));
        }
        let own_mount = |p: &Path| p.starts_with(DEV_DIR) || p.starts_with(PROC_DIR);
        let mut binds = std::collections::BTreeMap::new();
        for path in self.write.iter().chain(&self.listen_local) {
            if !own_mount(path) {
                binds.insert(path.clone(), Bind::ReadWrite);
            }
        }
        // A read-only path inside another bound path is already there with
        // the same content (or, behind a link, cannot be mounted at all:
        // bubblewrap cannot create a mount point in a read-only directory).
        let trampoline = trampoline.to_path_buf();
        let read_only: Vec<&PathBuf> = self
            .read
            .iter()
            .chain(&self.execute)
            .chain(std::iter::once(&trampoline))
            .filter(|p| !own_mount(p))
            .collect();
        let covered = |path: &Path| {
            self.write
                .iter()
                .chain(&self.listen_local)
                .chain(read_only.iter().copied())
                .any(|outer| outer != path && path.starts_with(outer))
        };
        for path in read_only.iter().copied() {
            if !covered(path) {
                binds.entry(path.clone()).or_insert(Bind::ReadOnly);
            }
        }
        for (paths, kind) in [
            (&self.protected, Bind::ReadOnly),
            (&self.protected_empty_dirs, Bind::EmptyReadOnlyDir),
            (&self.protected_empty_files, Bind::EmptyReadOnlyFile),
        ] {
            for path in paths {
                if !own_mount(path) {
                    binds.insert(path.clone(), kind);
                }
            }
        }
        let mut binds: Vec<(PathBuf, Bind)> = binds.into_iter().collect();
        binds.sort_by_key(|(path, _)| path.components().count());
        for (path, bind) in binds {
            push_bind(&mut args, path, bind);
        }
        args.push(OsString::from(PROGRAM_SEPARATOR));
        args
    }
}

/// Appends the bubblewrap mount arguments for one path.
fn push_bind(args: &mut Vec<OsString>, path: PathBuf, bind: Bind) {
    match bind {
        Bind::ReadOnly => {
            args.push(OsString::from(BWRAP_RO_BIND_TRY));
            args.push(path.as_os_str().to_owned());
            args.push(path.into_os_string());
        }
        Bind::ReadWrite => {
            args.push(OsString::from(BWRAP_BIND_TRY));
            args.push(path.as_os_str().to_owned());
            args.push(path.into_os_string());
        }
        Bind::EmptyReadOnlyDir => {
            args.push(OsString::from(BWRAP_TMPFS));
            args.push(path.as_os_str().to_owned());
            args.push(OsString::from(BWRAP_REMOUNT_RO));
            args.push(path.into_os_string());
        }
        Bind::EmptyReadOnlyFile => {
            args.push(OsString::from(BWRAP_RO_BIND));
            args.push(OsString::from(DEV_NULL));
            args.push(path.into_os_string());
        }
    }
}
