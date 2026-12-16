//! Ex commands added at run time (plugins): `:Store`, `:Harness`.

use std::collections::BTreeMap;

use crate::{CommandId, CompletionItem, ModalEngine, ModalError, parse_ex_command};

/// One Ex command added with [`ModalEngine::register_user_command`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserCommand {
    /// What the command dispatches, as [`crate::DispatchOutcome::Custom`].
    pub id: CommandId,
    /// Shown next to the name in command-line completion (may be empty).
    pub desc: String,
    /// Values offered for the first argument, known in advance.
    pub args: Vec<CompletionItem>,
    /// Whether the completer may ask the command's owner for more values
    /// ([`crate::CompletionQuery`]).
    pub complete: bool,
}

impl UserCommand {
    /// A command with a description and no argument values.
    #[must_use]
    pub fn new(id: CommandId, desc: &str) -> Self {
        Self {
            id,
            desc: desc.to_owned(),
            args: Vec::new(),
            complete: false,
        }
    }
}

/// User commands by name, in name order so completion lists them stably.
pub type UserCommands = BTreeMap<String, UserCommand>;

impl ModalEngine {
    /// Adds the Ex command `:name`, which dispatches
    /// [`crate::DispatchOutcome::Custom`]`(id)`; what follows the name is
    /// available from [`ModalEngine::take_custom_args`]. Its description and
    /// argument values are shown in command-line completion.
    ///
    /// Returns `false` and changes nothing when `name` is a built-in
    /// command or already taken, so a plugin can never shadow `:write`.
    pub fn register_user_command(&mut self, name: &str, command: UserCommand) -> bool {
        let builtin = !matches!(parse_ex_command(name), Err(ModalError::UnknownCommand(_)));
        if builtin || self.user_commands.contains_key(name) {
            return false;
        }
        self.user_commands.insert(name.to_owned(), command);
        true
    }

    /// The Ex commands added with [`ModalEngine::register_user_command`].
    #[must_use]
    pub const fn user_commands(&self) -> &UserCommands {
        &self.user_commands
    }
}
