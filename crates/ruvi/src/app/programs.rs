//! Runs the programs of `:!`, `:%!` and `:r !` (decision 0105) as the user,
//! outside any sandbox, like a terminal would. Only the engine decides which
//! line may run one ([`ruvi_modal::ex_run::ProgramRunner`]).

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ruvi_modal::InterruptSource;
#[cfg(not(unix))]
use ruvi_modal::ex_run::ProgramOutput;

use super::read_only_view::{PROGRAM_FILETYPE, open_view};
use crate::*;

#[cfg(unix)]
mod running;

/// Runs commands when `$SHELL` names none.
const DEFAULT_SHELL: &str = "/bin/sh";
/// The most that a program may print.
const MAX_PRINTED_BYTES: usize = 64 * 1024 * 1024;
/// What the view of a program's output is called.
const VIEW_NAME: &str = "Program output";

/// The user's shell.
pub(crate) struct Shell {
    path: PathBuf,
    interrupt: Arc<dyn InterruptSource>,
    max_printed: usize,
}

impl Shell {
    /// `$SHELL`, for programs that `interrupt` stops.
    pub(crate) fn new(interrupt: Arc<dyn InterruptSource>) -> Self {
        Self {
            path: shell_path(std::env::var_os("SHELL")),
            interrupt,
            max_printed: MAX_PRINTED_BYTES,
        }
    }
}

/// The shell that `named` gives. A relative one could come from the project.
fn shell_path(named: Option<OsString>) -> PathBuf {
    named
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| Path::new(DEFAULT_SHELL).to_path_buf())
}

#[cfg(not(unix))]
impl ruvi_modal::ex_run::ProgramRunner for Shell {
    fn run(&self, _: &str, _: Option<String>) -> Result<ProgramOutput, String> {
        let _ = (&self.path, &self.interrupt, self.max_printed);
        Err("Programs can't be run on this system yet".to_owned())
    }
}

/// Opens what the last `:!` printed in a read-only view.
pub(super) fn show_output(editor: &mut EditorState, modal: &mut ModalEngine, grid: &CellGrid) {
    if let Some(text) = modal.take_program_output() {
        open_view(VIEW_NAME, &text, PROGRAM_FILETYPE, editor, grid);
    }
}
