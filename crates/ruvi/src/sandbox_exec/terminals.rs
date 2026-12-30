//! Terminals for a sandbox that a service asked for (decision 0108).
//!
//! bubblewrap mounts a new `/dev/pts` in each sandbox, which has no terminal of
//! the computer or of another sandbox. The program may only use that one.

use std::fs::File;
use std::os::fd::AsFd;
use std::path::Path;

use landlock::{AccessFs, PathBeneath, PathFd, RulesetCreated, RulesetCreatedAttr};
use rustix::fs::fstatfs;

/// Where the sandbox's terminals appear. `/dev/ptmx` leads into it.
const TERMINALS_DIR: &str = "/dev/pts";
/// The terminal that a process is in. Opening it reaches no other.
const OWN_TERMINAL: &str = "/dev/tty";
/// The only name in a [`TERMINALS_DIR`] where nobody opened a terminal.
const NEW_TERMINAL: &str = "ptmx";
/// `DEVPTS_SUPER_MAGIC`: the kernel's file system of terminals.
const DEVPTS: u64 = 0x1cd1;

/// Lets the program open and use the terminals of this sandbox.
///
/// # Errors
/// When [`TERMINALS_DIR`] isn't a new one: then it could be the computer's.
pub fn allow(created: RulesetCreated) -> Result<RulesetCreated, String> {
    let dir = File::open(TERMINALS_DIR).map_err(|e| format!("{TERMINALS_DIR}: {e}"))?;
    check_new(&dir, Path::new(TERMINALS_DIR))?;
    let on_terminal = AccessFs::ReadFile | AccessFs::WriteFile | AccessFs::IoctlDev;
    let own = PathFd::new(OWN_TERMINAL).map_err(|e| e.to_string())?;
    created
        .add_rule(PathBeneath::new(dir, on_terminal | AccessFs::ReadDir))
        .and_then(|created| created.add_rule(PathBeneath::new(own, on_terminal)))
        .map_err(|e| format!("cannot allow terminals: {e}"))
}

/// Checks that the open `dir` at `path` holds terminals, and none yet.
fn check_new(dir: &File, path: &Path) -> Result<(), String> {
    let explain = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
    let kind = fstatfs(dir.as_fd()).map_err(|e| explain(&e))?.f_type;
    if u64::try_from(kind) != Ok(DEVPTS) {
        return Err(explain(&"not a folder of terminals"));
    }
    for entry in std::fs::read_dir(path).map_err(|e| explain(&e))? {
        if entry.map_err(|e| explain(&e))?.file_name() != NEW_TERMINAL {
            return Err(explain(&"has terminals from outside the sandbox"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Why: without bubblewrap's own mount, the rule would open the terminals
    /// the user works in.
    #[test]
    fn only_a_folder_of_terminals_passes() {
        let dir = tempfile::tempdir().unwrap();
        let open = File::open(dir.path()).unwrap();
        let error = check_new(&open, dir.path()).unwrap_err();
        assert!(error.contains("not a folder of terminals"), "{error}");
    }

    #[test]
    fn a_folder_with_a_terminal_in_it_does_not_pass() {
        let path = Path::new(TERMINALS_DIR);
        // A machine without terminals has nothing to open.
        let new = File::options().read(true).write(true).open("/dev/ptmx");
        let Ok(_terminal) = new else {
            return;
        };
        let error = check_new(&File::open(path).unwrap(), path).unwrap_err();
        assert!(error.contains("from outside"), "{error}");
    }
}
