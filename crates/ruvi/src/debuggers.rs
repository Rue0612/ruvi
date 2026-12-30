//! `ruvi --install-debugger / --remove-debugger / --list-debuggers`.
//!
//! Debuggers live in `$XDG_DATA_HOME/ruvi/debuggers/`. Which ones and which
//! versions is part of Ruvi (decision 0094).

use std::io::Write;
use std::path::PathBuf;

use clap::Args;
use ruvi_core::packages::PackageError;
use ruvi_core::packages::debuggers::{self, DebuggerSpec};
use ruvi_core::packages::guard::PackageGuard;
use ruvi_core::packages::servers::current_platform;

use crate::config::XdgPaths;

/// The debugger options of the command line.
#[derive(Args, Debug, Clone, Default, PartialEq, Eq)]
pub struct DebuggerArgs {
    /// Install debuggers (`codelldb`), or update them to the version this Ruvi uses, then exit.
    #[arg(long, value_name = "DEBUGGER", value_delimiter = ',', num_args = 1..)]
    pub install_debugger: Vec<String>,
    /// Delete debuggers installed by Ruvi, then exit.
    #[arg(long, value_name = "DEBUGGER", value_delimiter = ',', num_args = 1..)]
    pub remove_debugger: Vec<String>,
    /// List the debuggers Ruvi knows and what is installed, then exit.
    #[arg(long)]
    pub list_debuggers: bool,
}

/// A debugger command that runs instead of the editor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DebuggerCommand {
    /// `--install-debugger`.
    Install(Vec<String>),
    /// `--remove-debugger`.
    Remove(Vec<String>),
    /// `--list-debuggers`.
    List,
}

impl DebuggerArgs {
    /// The command they ask for, if any.
    #[must_use]
    pub fn command(&self) -> Option<DebuggerCommand> {
        if !self.install_debugger.is_empty() {
            Some(DebuggerCommand::Install(self.install_debugger.clone()))
        } else if !self.remove_debugger.is_empty() {
            Some(DebuggerCommand::Remove(self.remove_debugger.clone()))
        } else {
            self.list_debuggers.then_some(DebuggerCommand::List)
        }
    }
}

/// Where Ruvi installs debuggers.
pub(crate) fn debuggers_dir(paths: &XdgPaths) -> PathBuf {
    paths.data_dir.join("debuggers")
}

/// Runs a debugger command for this user. Returns the process exit code.
pub fn run_command(command: &DebuggerCommand) -> i32 {
    let (mut out, mut err) = (std::io::stdout(), std::io::stderr());
    match XdgPaths::resolve() {
        Ok(paths) => run(command, &paths, &debuggers::catalog(), &mut out, &mut err),
        Err(e) => {
            let _ = writeln!(err, "ruvi: {e}");
            1
        }
    }
}

fn run(
    command: &DebuggerCommand,
    paths: &XdgPaths,
    catalog: &[DebuggerSpec],
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    let (names, change): (_, fn(&XdgPaths, &[DebuggerSpec], &str) -> _) = match command {
        DebuggerCommand::Install(names) => (names, install),
        DebuggerCommand::Remove(names) => (names, remove),
        DebuggerCommand::List => {
            list(paths, catalog, out);
            return 0;
        }
    };
    let _guard = match PackageGuard::take(&paths.packages_guard_file(), true) {
        Ok(guard) => guard,
        Err(e) => {
            let _ = writeln!(err, "ruvi: {e}");
            return 1;
        }
    };
    let mut code = 0;
    for name in names {
        match change(paths, catalog, name) {
            Ok(done) => {
                let _ = writeln!(out, "{done}");
            }
            Err(e) => {
                let _ = writeln!(err, "ruvi: {e}");
                code = 1;
            }
        }
    }
    code
}

fn install(paths: &XdgPaths, catalog: &[DebuggerSpec], name: &str) -> Result<String, PackageError> {
    let spec = catalog
        .iter()
        .find(|spec| spec.name == name)
        .ok_or_else(|| PackageError::Unknown(name.to_owned()))?;
    let dir = debuggers_dir(paths);
    let version = &spec.version;
    if debuggers::program(&dir, spec).is_some() {
        return Ok(format!("Debugger {name} {version} is already installed"));
    }
    debuggers::install(&dir, spec, &current_platform())?;
    Ok(format!("Installed debugger {name} {version}"))
}

fn remove(paths: &XdgPaths, _: &[DebuggerSpec], name: &str) -> Result<String, PackageError> {
    if debuggers::remove(&debuggers_dir(paths), name)? {
        Ok(format!("Removed debugger {name}"))
    } else {
        Err(PackageError::NotInstalled(name.to_owned()))
    }
}

fn list(paths: &XdgPaths, catalog: &[DebuggerSpec], out: &mut dyn Write) {
    let dir = debuggers_dir(paths);
    let _ = writeln!(out, "Debuggers ({}):", dir.display());
    for spec in catalog {
        let DebuggerSpec { name, version, .. } = spec;
        let status = match debuggers::installed(&dir, name) {
            Some(_) if debuggers::program(&dir, spec).is_some() => format!("installed {version}"),
            Some(old) => format!(
                "installed {}, this Ruvi uses {version}: run `ruvi --install-debugger {name}`",
                old.version
            ),
            None => format!("not installed: run `ruvi --install-debugger {name}`"),
        };
        let _ = writeln!(out, "  {name:<14} {status}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run_to_strings(command: &DebuggerCommand, paths: &XdgPaths) -> (i32, String, String) {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = run(command, paths, &debuggers::catalog(), &mut out, &mut err);
        (
            code,
            String::from_utf8(out).unwrap(),
            String::from_utf8(err).unwrap(),
        )
    }

    #[test]
    fn lists_and_removes_what_is_installed() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = XdgPaths::from_dirs(
            tmp.path().join("config"),
            tmp.path().join("data"),
            tmp.path().join("state"),
        );
        let (code, out, _) = run_to_strings(&DebuggerCommand::List, &paths);
        assert_eq!(code, 0);
        assert!(out.contains("codelldb       not installed"), "{out}");

        let dir = debuggers_dir(&paths).join("codelldb");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("adapter"), "").unwrap();
        std::fs::write(
            dir.join("debugger.toml"),
            "version = \"0.1\"\nbin = \"adapter\"\n",
        )
        .unwrap();
        let (_, out, _) = run_to_strings(&DebuggerCommand::List, &paths);
        assert!(out.contains("installed 0.1, this Ruvi uses"), "{out}");

        let remove = DebuggerCommand::Remove(vec!["codelldb".into()]);
        let (code, out, _) = run_to_strings(&remove, &paths);
        assert_eq!((code, out.trim()), (0, "Removed debugger codelldb"));
        assert!(!dir.exists());
        let (code, _, err) = run_to_strings(&remove, &paths);
        assert_eq!(code, 1);
        assert!(err.contains("is not installed"), "{err}");

        let unknown = DebuggerCommand::Install(vec!["gdb".into()]);
        let (code, _, err) = run_to_strings(&unknown, &paths);
        assert_eq!(code, 1);
        assert!(err.contains("unknown package `gdb`"), "{err}");
    }
}
