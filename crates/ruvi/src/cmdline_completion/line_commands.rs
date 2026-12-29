//! The commands that work on lines, and all the built-in ones together.

use super::{Args, COMMANDS, Command, cmd};

/// Every Ex command the parser knows (a test keeps this in step with it).
pub(super) fn all_commands() -> impl Iterator<Item = &'static Command> {
    COMMANDS.iter().chain(LINE_COMMANDS)
}

const LINE_COMMANDS: &[Command] = &[
    cmd("delete", &["d"], "Delete lines", Args::None),
    cmd("yank", &["y"], "Yank lines", Args::None),
    cmd("move", &["m"], "Move lines below another", Args::None),
    cmd("copy", &["t", "co"], "Copy lines below another", Args::None),
    cmd("join", &["j"], "Join lines", Args::None),
    cmd("put", &["pu"], "Put a register below the line", Args::None),
    cmd(">", &[], "Indent lines", Args::None),
    cmd("<", &[], "Dedent lines", Args::None),
    cmd(
        "normal",
        &["norm"],
        "Type Normal mode keys on lines",
        Args::None,
    ),
    cmd("sort", &[], "Sort lines", Args::None),
    cmd(
        "global",
        &["g"],
        "Run a command on lines that match",
        Args::None,
    ),
    cmd(
        "vglobal",
        &["v"],
        "Run a command on lines that don't match",
        Args::None,
    ),
];
