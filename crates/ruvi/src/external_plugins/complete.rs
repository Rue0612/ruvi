//! Completion of plugin command arguments (`:help plugin-completion`): the
//! values a manifest or `command/register` lists, and `command/complete`
//! questions to running plugins.

use ruvi_core::packages::plugin_manifest::CommandDecl;
use ruvi_modal::{CompletionItem, CompletionQuery, UserCommand};
use ruvi_protocols::plugin::{CommandArg, CommandCompleteParams, CommandRegisterParams};
use ruvi_protocols::plugin_host::PluginState;

use super::{Externals, command_id, split_command_id};

/// One completion value, shown with its description.
fn item(name: &str, desc: &str) -> CompletionItem {
    CompletionItem {
        text: name.to_owned(),
        label: String::new(),
        detail: desc.to_owned(),
    }
}

/// The user command for a command a manifest declares.
pub(super) fn manifest_command(plugin: &str, command: &CommandDecl) -> UserCommand {
    UserCommand {
        id: command_id(plugin, &command.name),
        desc: command.desc.clone(),
        args: command
            .args
            .iter()
            .map(|a| item(&a.name, &a.desc))
            .collect(),
        complete: command.complete,
    }
}

/// The user command for a `command/register` call.
pub(super) fn registered_command(plugin: &str, params: &CommandRegisterParams) -> UserCommand {
    UserCommand {
        id: command_id(plugin, &params.name),
        desc: params.desc.clone(),
        args: params.args.iter().map(|a| item(&a.name, &a.desc)).collect(),
        complete: params.complete,
    }
}

/// The modal engine's view of a `command/complete` answer.
pub(super) fn answer(
    plugin: &str,
    params: CommandCompleteParams,
    items: &[CommandArg],
) -> (CompletionQuery, Vec<CompletionItem>) {
    let query = CompletionQuery {
        command: command_id(plugin, &params.name),
        name: params.name,
        args: params.args,
    };
    let items = items.iter().map(|a| item(&a.name, &a.desc)).collect();
    (query, items)
}

impl Externals {
    /// Sends `query` to the plugin that owns its command, when that plugin
    /// is running. Returns the empty answer at once otherwise: completion
    /// never starts a plugin (`:help plugin-completion`).
    #[must_use]
    pub fn request_completion(
        &mut self,
        query: &CompletionQuery,
    ) -> Option<(CompletionQuery, Vec<CompletionItem>)> {
        let running = split_command_id(query.command.as_str()).filter(|(plugin, _)| {
            self.host
                .status()
                .get(*plugin)
                .is_some_and(|s| s.state == PluginState::Running)
        });
        let Some((plugin, _)) = running else {
            return Some((query.clone(), Vec::new()));
        };
        let plugin = plugin.to_owned();
        self.host.complete(
            &plugin,
            CommandCompleteParams {
                name: query.name.clone(),
                args: query.args.clone(),
            },
        );
        None
    }
}
