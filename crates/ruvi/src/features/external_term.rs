//! External terminal launcher (`<leader>tt`).
//!
//! Opens a detached terminal window (Alacritty by default) in the directory of
//! the current file, like Rue's Neovim `jobstart({ 'alacritty', ... }, { detach = true })`.
//! The command is `external_terminal` in `config.toml`; `{dir}` is replaced by
//! the directory.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use ruvi_core::editor::EditorState;
use ruvi_core::sandbox::find_program;
use ruvi_modal::CommandId;

use crate::plugin::{HostRequest, LoadOn, Plugin, PluginContext, PluginSpec};

/// Name of the plugin.
pub const PLUGIN_NAME: &str = "external_term";
/// Command that opens the terminal.
pub const OPEN_COMMAND: &str = "external_term.open";
/// Replaced by the folder in the command.
const DIR_PLACEHOLDER: &str = "{dir}";

/// Lifecycle spec: loaded on the first `external_term.*` command.
#[must_use]
pub fn plugin_spec(command: Vec<String>) -> PluginSpec {
    PluginSpec {
        name: PLUGIN_NAME,
        load_on: LoadOn::Lazy,
        events: &[],
        command_prefix: Some("external_term"),
        factory: Box::new(move || Box::new(ExternalTerm { command })),
    }
}

/// The built-in external terminal plugin.
pub struct ExternalTerm {
    command: Vec<String>,
}

/// Directory of the active file, or the working directory for unnamed buffers.
fn target_dir(editor: &EditorState) -> PathBuf {
    let parent = editor
        .active_buffer()
        .path()
        .and_then(|p| p.parent())
        .filter(|p| !p.as_os_str().is_empty())
        .map(Path::to_path_buf);
    let dir = parent
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("."));
    if dir.is_relative() {
        std::env::current_dir().map_or(dir.clone(), |cwd| cwd.join(&dir))
    } else {
        dir
    }
}

/// Starts `command` in `dir`, detached from Ruvi's terminal. `filled` is a
/// placeholder of the command and its text.
pub(crate) fn spawn_detached(
    command: &[String],
    filled: (&str, &str),
    dir: &Path,
) -> std::io::Result<()> {
    let mut parts = command.iter().map(|a| a.replace(filled.0, filled.1));
    let Some(program) = parts.next() else {
        return Err(std::io::Error::other("empty command"));
    };
    // The program keeps the user's `$PATH`; only Ruvi looks for it in none of
    // the project's folders.
    let path = std::env::var_os("PATH");
    let found = find_program(&program, Path::new("/"), path.as_deref());
    let missing = || std::io::Error::from(std::io::ErrorKind::NotFound);
    let mut cmd = Command::new(found.ok_or_else(missing)?);
    cmd.args(parts)
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // Own process group: closing Ruvi's terminal does not hang it up.
        cmd.process_group(0);
    }
    let mut child = cmd.spawn()?;
    // Reap it when it exits, without blocking the editor.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

impl Plugin for ExternalTerm {
    fn name(&self) -> &'static str {
        PLUGIN_NAME
    }

    fn handle_command(&mut self, cmd: &CommandId, cx: &mut PluginContext<'_>) -> bool {
        if cmd.as_str() != OPEN_COMMAND {
            return false;
        }
        let dir = target_dir(cx.editor);
        let filled = (DIR_PLACEHOLDER, &*dir.to_string_lossy());
        if spawn_detached(&self.command, filled, &dir).is_err() {
            let name = self.command.first().map_or("terminal", String::as_str);
            cx.request(HostRequest::Message(format!(
                "WARN {name}: could not open the terminal"
            )));
        }
        true
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn spawns_in_dir_with_placeholder() {
        let tmp = tempfile::tempdir().unwrap();
        let out = tmp.path().join("out.txt");
        let command = vec![
            "sh".to_owned(),
            "-c".to_owned(),
            format!("printf '%s|%s' \"$1\" \"$(pwd)\" > {}", out.display()),
            "sh".to_owned(),
            "--working-directory={dir}".to_owned(),
        ];
        spawn_detached(
            &command,
            (DIR_PLACEHOLDER, &tmp.path().to_string_lossy()),
            tmp.path(),
        )
        .unwrap();
        for _ in 0..200 {
            if out.exists() && std::fs::metadata(&out).unwrap().len() > 0 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let text = std::fs::read_to_string(&out).unwrap();
        let dir = tmp.path().to_string_lossy();
        assert!(
            text.starts_with(&format!("--working-directory={dir}|")),
            "{text}"
        );
    }

    /// The terminal starts in the folder of the file, which can be anyone's.
    #[cfg(unix)]
    #[test]
    fn a_program_named_by_a_relative_path_does_not_start() {
        const NOTHING: (&str, &str) = (DIR_PLACEHOLDER, "");
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("term");
        std::fs::write(&program, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(program, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(spawn_detached(&["./term".into()], NOTHING, dir.path()).is_err());
    }

    #[test]
    fn missing_program_and_empty_command_fail() {
        const NOTHING: (&str, &str) = (DIR_PLACEHOLDER, "");
        let dir = Path::new(".");
        assert!(spawn_detached(&["ruvi-no-such-terminal".into()], NOTHING, dir).is_err());
        assert!(spawn_detached(&[], NOTHING, dir).is_err());
    }

    #[test]
    fn unnamed_buffer_uses_cwd() {
        let mut editor = EditorState::default();
        editor.open_text("x", None);
        assert_eq!(target_dir(&editor), std::env::current_dir().unwrap());
    }
}
