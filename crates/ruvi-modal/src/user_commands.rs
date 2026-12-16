//! Ex commands added at run time (plugins): `:Store`, `:Harness`.

use std::collections::BTreeMap;

use crate::{CommandId, ModalEngine, ModalError, parse_ex_command};

/// One Ex command added with [`ModalEngine::register_user_command`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserCommand {
    /// What the command dispatches, as [`crate::DispatchOutcome::Custom`].
    pub id: CommandId,
    /// Shown next to the name in command-line completion (may be empty).
    pub desc: String,
}

/// User commands by name, in name order so completion lists them stably.
pub type UserCommands = BTreeMap<String, UserCommand>;

impl ModalEngine {
    /// Adds the Ex command `:name`, which dispatches
    /// [`crate::DispatchOutcome::Custom`]`(id)`; what follows the name is
    /// available from [`ModalEngine::take_custom_args`]. `desc` is shown in
    /// command-line completion.
    ///
    /// Returns `false` and changes nothing when `name` is a built-in
    /// command or already taken, so a plugin can never shadow `:write`.
    pub fn register_user_command(&mut self, name: &str, id: CommandId, desc: &str) -> bool {
        let builtin = !matches!(parse_ex_command(name), Err(ModalError::UnknownCommand(_)));
        if builtin || self.user_commands.contains_key(name) {
            return false;
        }
        let command = UserCommand {
            id,
            desc: desc.to_owned(),
        };
        self.user_commands.insert(name.to_owned(), command);
        true
    }

    /// The Ex commands added with [`ModalEngine::register_user_command`].
    #[must_use]
    pub const fn user_commands(&self) -> &UserCommands {
        &self.user_commands
    }
}
