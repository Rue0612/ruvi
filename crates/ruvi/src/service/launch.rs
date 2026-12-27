//! Running the programs of a service: always through the launcher, with the
//! short environment of plugins, away from the project and the terminal, and
//! with their errors in the service's log.

use std::fs::File;
use std::io::{Read as _, Seek as _, SeekFrom};
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::Instant;

use ruvi_core::packages::services::ServiceCommand;
use ruvi_core::plugin_env::plugin_env;

use super::{POLL_EVERY, Services};
use crate::config::write_secure_file;
use crate::external_plugins::confirm::sanitize_line;

/// Where programs start: they may trust files of the folder they start in,
/// and the project isn't trusted.
const START_DIR: &str = "/";
/// How much of the end of the log Ruvi reads to say what went wrong.
const LOG_TAIL_BYTES: u64 = 4 * 1024;
/// Longest line of the log in a message, in characters.
const MAX_REASON_CHARS: usize = 200;

/// The file name of `command`'s program, as the user reads it.
pub(super) fn program_name(command: &ServiceCommand) -> String {
    let name = command.program.file_name().unwrap_or_default();
    sanitize_line(&name.to_string_lossy())
}

impl Services {
    /// Empties the log of `plugin`'s service, for its next start.
    pub(super) fn clear_log(&self, plugin: &str) -> Result<(), String> {
        let path = self.log_file(plugin);
        write_secure_file(&path, b"")
            .map_err(|err| format!("cannot write {}: {err}", path.display()))
    }

    /// Runs `command` for `plugin`, with the variables `env` names besides the
    /// ones every plugin gets. It writes its errors at the end of the log.
    pub(super) fn spawn(
        &self,
        plugin: &str,
        command: &ServiceCommand,
        env: &[String],
    ) -> Result<Child, String> {
        let fail = |err: std::io::Error| format!("cannot run {}: {err}", program_name(command));
        let Some((launcher, first_args)) = self.launcher.split_first() else {
            return Err("cannot find the ruvi binary, which starts it".to_owned());
        };
        let path = self.log_file(plugin);
        if !path.exists() {
            self.clear_log(plugin)?;
        }
        let log = File::options().append(true).open(&path).map_err(fail)?;
        Command::new(launcher)
            .args(first_args)
            .arg(&command.program)
            .args(&command.args)
            .env_clear()
            .envs(plugin_env(std::env::vars_os(), env))
            .current_dir(START_DIR)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(log)
            .spawn()
            .map_err(fail)
    }

    /// Ends `what` with the last line of `plugin`'s log and where the log is.
    pub(super) fn explain(&self, plugin: &str, what: &str) -> String {
        let log = self.log_file(plugin);
        let reason = last_line(&log).map_or_else(String::new, |line| format!(": {line}"));
        format!("{what}{reason} (log: {})", log.display())
    }
}

/// Waits for `child` until `end`. `None` when it still runs.
pub(super) fn wait(child: &mut Child, end: Instant) -> std::io::Result<Option<ExitStatus>> {
    loop {
        let status = child.try_wait()?;
        if status.is_some() || Instant::now() >= end {
            return Ok(status);
        }
        std::thread::sleep(POLL_EVERY);
    }
}

/// Ends `child` and what it started, at once.
pub(super) fn kill(mut child: Child) {
    // Not reaped yet, so its number is still its own. It leads a group unless
    // it was too early to become a session of its own.
    #[cfg(unix)]
    if let Some(pid) = i32::try_from(child.id())
        .ok()
        .and_then(rustix::process::Pid::from_raw)
    {
        let _ = rustix::process::kill_process_group(pid, rustix::process::Signal::KILL);
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// The last line of the file at `path` that says something.
pub(crate) fn last_line(path: &Path) -> Option<String> {
    let mut file = File::open(path).ok()?;
    let start = file.metadata().ok()?.len().saturating_sub(LOG_TAIL_BYTES);
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut tail = Vec::new();
    file.take(LOG_TAIL_BYTES).read_to_end(&mut tail).ok()?;
    let tail = String::from_utf8_lossy(&tail);
    let line = tail.lines().rev().find(|line| !line.trim().is_empty())?;
    let short: String = line.trim().chars().take(MAX_REASON_CHARS).collect();
    Some(sanitize_line(&short))
}
