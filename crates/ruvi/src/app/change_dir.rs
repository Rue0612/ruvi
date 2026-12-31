//! `:cd` and `:pwd`: the folder that relative names start from.
//!
//! Only that changes. The project, what plugins may read and which folders
//! are trusted keep the full paths they started with (decision 0105).

use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use ruvi_modal::ex_run::{CHANGE_DIR_COMMAND, PRINT_DIR_COMMAND};

use crate::*;

/// Where `:cd -` goes. Beside the working directory, which the whole process
/// shares too.
static PREVIOUS: Mutex<Option<PathBuf>> = Mutex::new(None);

/// The folder that `cmd` names, when it is a `:cd`.
fn argument(cmd: &str) -> Option<&str> {
    let rest = cmd.strip_prefix(CHANGE_DIR_COMMAND)?;
    (rest.is_empty() || rest.starts_with(' ')).then(|| rest.trim())
}

/// Whether `cmd` is `:cd` or `:pwd`.
pub(super) fn is_command(cmd: &str) -> bool {
    cmd == PRINT_DIR_COMMAND || argument(cmd).is_some()
}

/// Runs `:cd` or `:pwd` and tells the folder.
pub(super) fn run_command(cmd: &str, editor: &mut EditorState, modal: &mut ModalEngine) {
    let went = match argument(cmd) {
        Some(to) => change_to(to, editor),
        None => Ok(()),
    };
    let message = went.and_then(|()| {
        std::env::current_dir()
            .map(|dir| dir.display().to_string())
            .map_err(|err| format!("Cannot tell the working directory: {err}"))
    });
    match message {
        Ok(dir) => modal.set_status_message(Some(dir)),
        Err(err) => modal.show_error(err),
    }
}

fn change_to(to: &str, editor: &mut EditorState) -> Result<(), String> {
    let mut previous = PREVIOUS.lock().unwrap_or_else(PoisonError::into_inner);
    let home = etcetera::home_dir().ok();
    let target = target(to, home.as_deref(), previous.as_deref())?;
    let before = std::env::current_dir().ok();
    std::env::set_current_dir(&target)
        .map_err(|err| format!("Cannot go to {}: {err}", target.display()))?;
    *previous = before;
    let mut statusline = editor.statusline_settings().clone();
    statusline.cwd = std::env::current_dir().ok();
    editor.set_statusline_settings(statusline);
    Ok(())
}

/// The folder that `to` stands for: none is the home folder, `-` the one
/// before.
fn target(to: &str, home: Option<&Path>, previous: Option<&Path>) -> Result<PathBuf, String> {
    if to == "-" {
        let previous = previous.ok_or("E186: No previous directory")?;
        return Ok(previous.to_path_buf());
    }
    let in_home = match to {
        "" | "~" => Some(""),
        _ => to.strip_prefix("~/"),
    };
    match in_home {
        Some(rest) => home
            .map(|home| home.join(rest))
            .ok_or_else(|| "Cannot find the home folder".to_owned()),
        None => Ok(PathBuf::from(to)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_stand_for_folders() {
        let home = Some(Path::new("/home/me"));
        let previous = Some(Path::new("/before"));
        for (to, want) in [
            ("", "/home/me/"),
            ("~", "/home/me/"),
            ("~/src", "/home/me/src"),
            ("-", "/before"),
            ("..", ".."),
            ("a b", "a b"),
            ("~other", "~other"),
        ] {
            assert_eq!(target(to, home, previous), Ok(PathBuf::from(want)), "{to}");
        }
        assert!(target("-", home, None).unwrap_err().contains("E186"));
        assert!(target("~", None, None).is_err());
    }

    #[test]
    fn only_its_own_commands_are_taken() {
        assert!(is_command("dir.change"));
        assert!(is_command("dir.change /tmp"));
        assert!(is_command("dir.print"));
        assert!(!is_command("dir.changes"));
        assert!(!is_command("lsp.trust"));
    }
}
