//! The bubblewrap command line of a service's sandbox.

use std::ffi::OsString;
use std::fs::{File, TryLockError};
use std::io;
use std::os::fd::{AsRawFd, BorrowedFd};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rustix::fs::{CWD, Mode, OFlags, openat};
use thiserror::Error;

use super::super::bwrap::{
    BWRAP_DEV, BWRAP_DIE_WITH_PARENT, BWRAP_DISABLE_USERNS, BWRAP_NEW_SESSION, BWRAP_PROC,
    BWRAP_UNSHARE_ALL, BWRAP_UNSHARE_USER, DEV_DIR, PROC_DIR,
};
use super::super::{PROGRAM_SEPARATOR, SANDBOX_EXEC_FLAG};
use super::plan::{ChildMount, Show, is_system, loaded_libraries, system_dirs};
use super::{ChildSandbox, TRAMPOLINE, TRAMPOLINE_DIR};

/// bubblewrap: mounts of an open file or folder. It checks after the mount
/// that it is still the same one.
const BWRAP_BIND_FD: &str = "--bind-fd";
pub(in crate::sandbox) const BWRAP_RO_BIND_FD: &str = "--ro-bind-fd";
/// bubblewrap: an empty folder, and no more changes to a mount.
const BWRAP_TMPFS: &str = "--tmpfs";
const BWRAP_REMOUNT_RO: &str = "--remount-ro";
/// bubblewrap: start with no variables at all.
const BWRAP_CLEARENV: &str = "--clearenv";
const BWRAP_CHDIR: &str = "--chdir";
/// bubblewrap: writes there which process is the first one inside.
pub const BWRAP_INFO_FD: &str = "--info-fd";
/// bubblewrap: once everything is mounted, waits for something to read there.
pub const BWRAP_BLOCK_FD: &str = "--block-fd";
/// The file of the program that runs.
const OWN_PROGRAM: &str = "/proc/self/exe";
/// Holds a system folder, and must not come from the service either.
const NIX_DIR: &str = "/nix";

/// This program, run inside every sandbox of services to apply Landlock, the
/// limits and the system call filter. Kept open, because an update replaces
/// the file.
#[derive(Debug)]
pub struct Trampoline(File);

/// The sign that Ruvi lives, for as long as the returned file is open.
/// bubblewrap ends with the process that started it only some moments after
/// its start, and one that lost Ruvi before would go on for ever. So the
/// process that makes sandboxes with `program` holds its lock, which the system
/// takes back when Ruvi ends however that happens, and the program in the
/// sandbox starts nothing without it ([`starter_lives`]). No sandbox inherits
/// this file.
///
/// # Errors
/// When it can't be locked, or another process has the lock.
pub fn sign_of_life(program: &Path) -> io::Result<File> {
    let file = File::open(program)?;
    file.try_lock()?;
    Ok(file)
}

/// Whether the [`sign_of_life`] of the program that runs here is still there.
/// For the program itself, once it is in its sandbox. Several can look at once:
/// they share the lock, and only Ruvi has it alone.
///
/// # Errors
/// When the system can't tell.
pub fn starter_lives() -> io::Result<bool> {
    match File::open(OWN_PROGRAM)?.try_lock_shared() {
        Ok(()) => Ok(false),
        Err(TryLockError::WouldBlock) => Ok(true),
        Err(TryLockError::Error(error)) => Err(error),
    }
}

/// Why there is no trampoline.
#[derive(Debug, Error)]
pub enum TrampolineError {
    /// It can't be opened.
    #[error("cannot open Ruvi's own program: {0}")]
    Open(#[from] io::Error),
    /// It needs a library that a sandbox could replace.
    #[error("Ruvi loads {}, which is outside the system's folders", .0.display())]
    Loads(PathBuf),
}

impl Trampoline {
    /// The trampoline at `program`: this same program.
    ///
    /// # Errors
    /// [`TrampolineError::Loads`] when a library of this process isn't in one
    /// of the folders that a service can't cover.
    pub fn open(program: &Path) -> Result<Self, TrampolineError> {
        for file in loaded_libraries()? {
            let real = file.canonicalize().unwrap_or_else(|_| file.clone());
            if !is_system(&real) {
                return Err(TrampolineError::Loads(file));
            }
        }
        Ok(Self(File::open(program)?))
    }
}

/// The arguments for bubblewrap, and the open files they name by number,
/// which bubblewrap must inherit.
#[derive(Debug)]
pub struct ChildCommand {
    /// Every argument.
    pub args: Vec<OsString>,
    /// The open files.
    pub files: Vec<Arc<File>>,
}

impl ChildCommand {
    fn new() -> Self {
        Self {
            args: Vec::new(),
            files: Vec::new(),
        }
    }

    fn push<const N: usize>(&mut self, args: [&dyn AsRef<std::ffi::OsStr>; N]) {
        self.args.extend(args.map(|arg| arg.as_ref().to_owned()));
    }

    /// Mounts the open `file` at `dest`.
    fn bind(&mut self, file: Arc<File>, dest: &Path, write: bool) {
        let flag = if write {
            BWRAP_BIND_FD
        } else {
            BWRAP_RO_BIND_FD
        };
        self.push([&flag, &file.as_raw_fd().to_string(), &dest]);
        self.files.push(file);
    }

    fn mount(&mut self, mount: &ChildMount) {
        match &mount.show {
            Show::Place { place, write } => {
                if let Some(file) = place.file() {
                    self.bind(Arc::clone(file), &mount.dest, *write);
                }
            }
            Show::Nothing => {
                self.push([&BWRAP_TMPFS, &mount.dest]);
                self.push([&BWRAP_REMOUNT_RO, &mount.dest]);
            }
        }
    }

    /// Mounts the system's folders, over whatever is there by now.
    fn mount_system(&mut self) -> io::Result<()> {
        for dir in system_dirs() {
            let flags = OFlags::PATH | OFlags::DIRECTORY | OFlags::CLOEXEC;
            let opened = match openat(CWD, dir, flags, Mode::empty()) {
                Ok(opened) => Arc::new(File::from(opened)),
                Err(rustix::io::Errno::NOENT) => continue,
                Err(error) => return Err(error.into()),
            };
            if dir.starts_with(NIX_DIR) {
                self.push([&BWRAP_TMPFS, &NIX_DIR]);
            }
            self.bind(opened, dir, false);
        }
        self.push([&BWRAP_PROC, &PROC_DIR, &BWRAP_DEV, &DEV_DIR]);
        Ok(())
    }

    /// Mounts the trampoline in a folder of its own. Straight at the root, a
    /// file of the service's could be under it, and come out again when the
    /// service deletes that file.
    fn mount_trampoline(&mut self, trampoline: &Trampoline) -> io::Result<()> {
        self.push([&BWRAP_TMPFS, &TRAMPOLINE_DIR]);
        // One that was deleted can't be mounted, and has to fail: a copy of it
        // would not have the lock.
        self.bind(
            Arc::new(trampoline.0.try_clone()?),
            Path::new(TRAMPOLINE),
            false,
        );
        self.push([&BWRAP_REMOUNT_RO, &TRAMPOLINE_DIR]);
        Ok(())
    }
}

impl ChildSandbox {
    /// The command that makes this sandbox. bubblewrap writes to `info` which
    /// process is the first inside, and waits for `go` before the trampoline
    /// starts.
    ///
    /// # Errors
    /// When a folder of the system can't be opened.
    pub fn command(
        &self,
        trampoline: &Trampoline,
        info: BorrowedFd<'_>,
        go: BorrowedFd<'_>,
    ) -> io::Result<ChildCommand> {
        let mut command = ChildCommand::new();
        command.push([&BWRAP_UNSHARE_USER, &BWRAP_DISABLE_USERNS]);
        command.push([&BWRAP_UNSHARE_ALL, &BWRAP_DIE_WITH_PARENT]);
        command.push([&BWRAP_NEW_SESSION, &BWRAP_CLEARENV]);
        command.push([&BWRAP_INFO_FD, &info.as_raw_fd().to_string()]);
        command.push([&BWRAP_BLOCK_FD, &go.as_raw_fd().to_string()]);
        // The order matters: see the module.
        for mount in &self.mounts {
            command.mount(mount);
        }
        command.mount_system()?;
        command.mount_trampoline(trampoline)?;
        for mount in &self.system_covers {
            command.mount(mount);
        }
        command.push([&BWRAP_CHDIR, &self.working_dir]);
        command.push([&PROGRAM_SEPARATOR, &TRAMPOLINE, &SANDBOX_EXEC_FLAG]);
        command.args.extend(self.policy.to_args());
        command.push([&self.program]);
        command.args.extend(self.args.iter().map(OsString::from));
        Ok(command)
    }
}

#[cfg(test)]
mod tests {
    use std::os::fd::AsFd;

    use super::*;
    use crate::sandbox::SandboxPolicy;

    #[test]
    fn the_trampoline_comes_after_all_that_the_service_controls() {
        let mounts = ["/shown", "/run/x"].map(|dest| ChildMount {
            dest: dest.into(),
            show: Show::Nothing,
        });
        let sandbox = ChildSandbox {
            mounts: mounts.into(),
            system_covers: vec![ChildMount {
                dest: "/usr/lib/git-core".into(),
                show: Show::Nothing,
            }],
            policy: SandboxPolicy::default(),
            program: "true".to_owned(),
            args: Vec::new(),
            working_dir: "/".into(),
        };
        let own = std::env::current_exe().unwrap();
        // Not `Trampoline::open`: another test loads a grammar from a temporary
        // folder into this process, which it rightly refuses.
        let trampoline = Trampoline(File::open(own).unwrap());
        let null = File::open("/dev/null").unwrap();
        let command = sandbox
            .command(&trampoline, null.as_fd(), null.as_fd())
            .unwrap();
        let at = |arg: &str| {
            let last = command.args.iter().rposition(|a| a == arg);
            last.unwrap_or_else(|| panic!("{arg}"))
        };
        let program = command.args.iter().position(|a| a == TRAMPOLINE).unwrap();
        for (earlier, later) in [
            (at("/shown"), at("/usr")),
            (at("/run/x"), at("/usr")),
            (at("/usr"), at("/proc")),
            (at("/proc"), at("/dev")),
            (at("/etc"), program),
            (at("/dev"), program),
            (program, at("/usr/lib/git-core")),
        ] {
            assert!(earlier < later, "{:?}", command.args);
        }
    }
}
