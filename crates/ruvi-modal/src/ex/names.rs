//! Built-in Ex command name registry and lifecycle custom command ID helpers.

use std::borrow::Cow;

use super::DirCommand;
use crate::actions::{CommandId, ExCommand};
use crate::ex_run::{CHANGE_DIR_COMMAND, PRINT_DIR_COMMAND};

/// Vim's `:tabN` (previous tab) is not `:tabn` (next tab): the one name
/// where the capital means something.
const PREVIOUS_TAB: &str = "tabN";

/// The registry spelling of a typed command name. Commands work in any
/// case (decision 0055), so this lower-cases it, except `tabN`
/// typed exactly.
#[must_use]
pub fn canonical_ex_name(typed: &str) -> Cow<'_, str> {
    if typed == PREVIOUS_TAB || !typed.bytes().any(|b| b.is_ascii_uppercase()) {
        Cow::Borrowed(typed)
    } else {
        Cow::Owned(typed.to_ascii_lowercase())
    }
}

/// Every Ex command name and alias recognized by [`super::parse_ex_command`].
///
/// Kept in step with the `match cmd` arms in [`super::parse_ex_command`] so
/// command-line completion can assert full parity.
pub const EX_COMMAND_NAMES: &[&str] = &[
    "conf",
    "confirm",
    "q",
    "quit",
    "q!",
    "quit!",
    "qa",
    "qall",
    "qa!",
    "qall!",
    "w",
    "write",
    "w!",
    "write!",
    "wq",
    "wq!",
    "wa",
    "wall",
    "lsprename",
    "cd",
    "cd!",
    "chd",
    "chdir",
    "pw",
    "pwd",
    "trust",
    "che",
    "checkhealth",
    "lspinfo",
    "lsprestart",
    "plugins",
    "pluginrestart",
    "wqa",
    "wqall",
    "x",
    "xit",
    "x!",
    "xit!",
    "cq",
    "cquit",
    "noh",
    "nohlsearch",
    "e",
    "edit",
    "e!",
    "edit!",
    "bn",
    "bnext",
    "bp",
    "bprev",
    "bprevious",
    "bd",
    "bdelete",
    "bd!",
    "bdelete!",
    "mes",
    "messages",
    "b",
    "buffer",
    "b!",
    "buffer!",
    "reg",
    "registers",
    "di",
    "display",
    "marks",
    "ju",
    "jumps",
    "sav",
    "saveas",
    "sav!",
    "saveas!",
    "ene",
    "enew",
    "ene!",
    "enew!",
    "u",
    "un",
    "undo",
    "red",
    "redo",
    "ea",
    "earlier",
    "lat",
    "later",
    "ls",
    "buffers",
    "sp",
    "split",
    "vs",
    "vsplit",
    "clo",
    "close",
    "on",
    "only",
    "pin",
    "tabnew",
    "tabe",
    "tabedit",
    "tabc",
    "tabclose",
    "tabn",
    "tabnext",
    "tabp",
    "tabprev",
    "tabprevious",
    "tabN",
    "cn",
    "cnext",
    "cp",
    "cprev",
    "cprevious",
    "cfir",
    "cfirst",
    "cla",
    "clast",
    "cc",
    "cope",
    "copen",
    "ccl",
    "cclose",
    "lne",
    "lnext",
    "lp",
    "lprev",
    "lprevious",
    "lfir",
    "lfirst",
    "lla",
    "llast",
    "ll",
    "lop",
    "lopen",
    "lcl",
    "lclose",
    "diffthis",
    "diffoff",
    "diffoff!",
    "diffs",
    "diffsplit",
    "windo",
    "h",
    "help",
    "packages",
    "colo",
    "colorscheme",
    "set",
    "se",
    "d",
    "delete",
    "y",
    "yank",
    "m",
    "move",
    "t",
    "co",
    "copy",
    "j",
    "join",
    "pu",
    "put",
    ">",
    "<",
    "norm",
    "normal",
    "sort",
    "ret",
    "retab",
    "g",
    "global",
    "v",
    "vglobal",
];

/// Maps lifecycle Ex commands to their host custom [`CommandId`].
pub(crate) fn lifecycle_command_id(cmd: &ExCommand) -> Option<CommandId> {
    let with_opt = |base: &str, arg: &Option<String>| match arg {
        Some(a) => CommandId::new(format!("{base} {a}")),
        None => CommandId::new(base),
    };
    match cmd {
        ExCommand::WorkingDir(DirCommand::Change(path)) => Some(with_opt(CHANGE_DIR_COMMAND, path)),
        ExCommand::WorkingDir(DirCommand::Print) => Some(CommandId::new(PRINT_DIR_COMMAND)),
        ExCommand::Trust(path) => Some(with_opt(crate::LSP_TRUST_COMMAND, path)),
        ExCommand::CheckHealth => Some(CommandId::new(crate::CHECK_HEALTH_COMMAND)),
        ExCommand::LspInfo => Some(CommandId::new(crate::LSP_INFO_COMMAND)),
        ExCommand::LspRestart(server) => Some(with_opt(crate::LSP_RESTART_COMMAND, server)),
        ExCommand::Plugins => Some(CommandId::new(crate::PLUGINS_INFO_COMMAND)),
        ExCommand::PluginRestart(name) => Some(with_opt(crate::PLUGIN_RESTART_COMMAND, name)),
        ExCommand::ColorScheme { name, save } => Some(match (save, name) {
            (true, Some(n)) => CommandId::new(format!("{} --save {n}", crate::COLORSCHEME_COMMAND)),
            (_, Some(n)) => CommandId::new(format!("{} {n}", crate::COLORSCHEME_COMMAND)),
            (_, None) => CommandId::new(crate::COLORSCHEME_COMMAND),
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions::ModalError;
    use crate::ex::parse_ex_command;

    #[test]
    fn colorscheme_parses_query_apply_save_and_alias() {
        assert_eq!(
            parse_ex_command("colorscheme").unwrap(),
            ExCommand::ColorScheme {
                name: None,
                save: false,
            }
        );
        assert_eq!(
            parse_ex_command("colo").unwrap(),
            ExCommand::ColorScheme {
                name: None,
                save: false,
            }
        );
        assert_eq!(
            parse_ex_command("colorscheme ruvi-light").unwrap(),
            ExCommand::ColorScheme {
                name: Some("ruvi-light".to_owned()),
                save: false,
            }
        );
        assert_eq!(
            parse_ex_command("COLO high-contrast").unwrap(),
            ExCommand::ColorScheme {
                name: Some("high-contrast".to_owned()),
                save: false,
            }
        );
        assert_eq!(
            parse_ex_command("colorscheme --save ruvi-light").unwrap(),
            ExCommand::ColorScheme {
                name: Some("ruvi-light".to_owned()),
                save: true,
            }
        );
        assert_eq!(
            parse_ex_command("colo --save custom-theme").unwrap(),
            ExCommand::ColorScheme {
                name: Some("custom-theme".to_owned()),
                save: true,
            }
        );
    }

    #[test]
    fn colorscheme_rejects_missing_or_extra_arguments() {
        assert!(matches!(
            parse_ex_command("colorscheme --save"),
            Err(ModalError::InvalidCommandArgs(_))
        ));
        assert!(matches!(
            parse_ex_command("colo --save a b"),
            Err(ModalError::InvalidCommandArgs(_))
        ));
        assert!(matches!(
            parse_ex_command("colorscheme a b"),
            Err(ModalError::InvalidCommandArgs(_))
        ));
    }

    #[test]
    fn colorscheme_maps_to_lifecycle_command_ids() {
        assert_eq!(
            lifecycle_command_id(&ExCommand::ColorScheme {
                name: None,
                save: false,
            }),
            Some(CommandId::new("theme.colorscheme"))
        );
        assert_eq!(
            lifecycle_command_id(&ExCommand::ColorScheme {
                name: Some("ruvi-light".to_owned()),
                save: false,
            }),
            Some(CommandId::new("theme.colorscheme ruvi-light"))
        );
        assert_eq!(
            lifecycle_command_id(&ExCommand::ColorScheme {
                name: Some("ruvi-light".to_owned()),
                save: true,
            }),
            Some(CommandId::new("theme.colorscheme --save ruvi-light"))
        );
    }
}
