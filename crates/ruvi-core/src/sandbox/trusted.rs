//! Finding a program that nobody but the system's administrator could have
//! put there, for what decides whether a sandbox holds.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use crate::path_util::is_executable;

/// Where systems keep their programs, for a `$PATH` that leaves them out.
const SYSTEM_PROGRAM_DIRS: &[&str] = &[
    "/usr/bin",
    "/bin",
    "/usr/local/bin",
    "/run/current-system/sw/bin",
];

/// The program `name` from the first folder of `path_var`, and then of the
/// system's own, where it belongs to the system: the file and every folder
/// around it are root's, and nobody else can replace them. Returns its real
/// path.
///
/// Another program of the user, such as an agent, could write one to the
/// user's own folders.
#[must_use]
pub fn find_system_program(name: &str, path_var: Option<&OsStr>) -> Option<PathBuf> {
    let search = path_var.map(std::env::split_paths).into_iter().flatten();
    search
        .chain(SYSTEM_PROGRAM_DIRS.iter().map(PathBuf::from))
        .filter(|dir| dir.is_absolute())
        .filter_map(|dir| dir.join(name).canonicalize().ok())
        .find(|program| is_executable(program) && belongs_to_system(program))
}

/// Whether only root can change or replace `real`, a path without links.
#[cfg(unix)]
fn belongs_to_system(real: &Path) -> bool {
    use std::os::unix::fs::MetadataExt as _;
    const ROOT: u32 = 0;
    const WRITABLE_BY_OTHERS: u32 = 0o022;
    /// In such a folder others can add files, but not replace root's: the
    /// store of Nix is one.
    const STICKY: u32 = 0o1000;
    real.ancestors().all(|path| {
        path.symlink_metadata().is_ok_and(|meta| {
            let closed = meta.mode() & WRITABLE_BY_OTHERS == 0;
            let keeps = meta.is_dir() && meta.mode() & STICKY != 0;
            meta.uid() == ROOT && (closed || keeps)
        })
    })
}

/// Systems without the plugin sandbox have nothing to start.
#[cfg(not(unix))]
fn belongs_to_system(_real: &Path) -> bool {
    false
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::{PermissionsExt as _, symlink};

    use super::*;
    use crate::needs::{Need, available};

    fn write_program(dir: &Path, name: &str) -> PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    /// Why: an agent can write to the user's own folders, and what it puts
    /// there must not be what confines it.
    #[test]
    fn a_program_others_could_replace_is_not_found() {
        if !available(&[Need::RootOwner]) {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let open = dir.path().join("open");
        std::fs::create_dir(&open).unwrap();
        std::fs::set_permissions(&open, std::fs::Permissions::from_mode(0o777)).unwrap();
        write_program(&open, "sh");
        write_program(&open, "only-here");
        let path_var = Some(open.as_os_str());
        assert_eq!(find_system_program("only-here", path_var), None);
        let shell = find_system_program("sh", path_var).unwrap();
        assert!(!shell.starts_with(&open), "{}", shell.display());
    }

    #[test]
    fn a_link_counts_as_where_it_leads() {
        if !available(&[Need::RootOwner]) {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let shell = Path::new("/bin/sh").canonicalize().unwrap();
        symlink("/bin/sh", dir.path().join("linked")).unwrap();
        let found = find_system_program("linked", Some(dir.path().as_os_str()));
        assert_eq!(found, Some(shell));
    }

    #[test]
    fn a_missing_path_variable_and_relative_folders_change_nothing() {
        if !available(&[Need::RootOwner]) {
            return;
        }
        assert!(find_system_program("sh", None).is_some());
        assert_eq!(
            find_system_program("sh", None),
            find_system_program("sh", Some("bin:.".as_ref()))
        );
        assert_eq!(find_system_program("no-such-program", None), None);
    }
}
