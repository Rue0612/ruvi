//! The commands as a list to choose from (`<leader>sc`).

use ruvi_modal::UserCommands;

use super::{Args, all_commands};

/// Every command, built in then added by plugins: what to put on the command
/// line, and what it does. A command that takes arguments ends in a blank.
pub(crate) fn listed_commands(user: &UserCommands) -> Vec<(String, String)> {
    let builtin = all_commands().map(|c| {
        let blank = if c.args == Args::None { "" } else { " " };
        (format!("{}{blank}", c.name), c.desc.to_owned())
    });
    let added = user
        .iter()
        .map(|(name, c)| (name.to_owned(), c.desc.clone()));
    builtin.chain(added).collect()
}
