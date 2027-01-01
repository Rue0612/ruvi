//! `help/topics` and `help/keys`: Ruvi's documentation for plugins
//! (decision 0064).
//!
//! `config.toml` can hold paths and secrets, so what leaves here comes only
//! from Ruvi's own tables and from the plugins' manifests, never from text the
//! user wrote.

use ruvi_modal::keymap_spec::{
    CHAT_CONTEXT, CHAT_FILETYPE, DefaultBinding, HOME_CONTEXT, HOME_FILETYPE, MAP_CONTEXT,
    MAP_EDIT_CONTEXT, MAP_EDIT_FILETYPE, MAP_FILETYPE, PULLS_CONTEXT, PULLS_FILETYPE,
    name_of_action,
};
use ruvi_modal::{
    KeyScope, KeySequence, KeymapEntry, KeymapRegistry, ModalEngine, UserCommands,
    find_user_command,
};
use ruvi_protocols::plugin::{
    CommandArg, HelpCommand, HelpKey, HelpKeysResult, HelpTopic, HelpTopicsResult,
};

use crate::cmdline_completion::find_command;
use crate::config::DIALOG_CONTEXT;
use crate::features::file_tree;
use crate::features::picker::choose;
use crate::help::all_topics;
use crate::keymaps::{default_rows, scope_label};

/// What a key bound to a command line does, when its command isn't known.
const USERS_OWN: &str = "a command of the user's own";
/// What the approve key does.
const APPROVE: &str = "Answer yes to a question";

/// `help/topics`: every page of `:help`.
pub(super) fn topics() -> HelpTopicsResult {
    let topics = all_topics().iter().map(|page| HelpTopic {
        name: page.name.to_owned(),
        title: page.title.to_owned(),
        aliases: page.aliases.iter().map(|&a| a.to_owned()).collect(),
        text: page.markdown.to_owned(),
    });
    HelpTopicsResult {
        topics: topics.collect(),
    }
}

/// `help/keys`: the keys in effect and the commands of plugins.
pub(super) fn keys(modal: &ModalEngine, approve_key: char) -> HelpKeysResult {
    let registry = modal.registry();
    let commands = modal.user_commands();
    let bound: Vec<Bound> = registry
        .all_entries()
        .into_iter()
        .map(|(scope, entry)| Bound::new(&scope, &entry))
        .collect();
    let mut keys: Vec<HelpKey> = Vec::new();
    for key in &bound {
        let key = HelpKey {
            context: key.context.clone(),
            keys: key.keys.clone(),
            desc: key.describe(commands),
        };
        // Visual scopes repeat for `v`, `V` and `<C-v>`.
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    keys.push(HelpKey {
        context: DIALOG_CONTEXT.to_owned(),
        keys: approve_key.to_string(),
        desc: APPROVE.to_owned(),
    });
    let leaders = registry.leaders();
    HelpKeysResult {
        leader: leaders.leader.to_notation(),
        local_leader: leaders.localleader.to_notation(),
        keys,
        off: off(registry, &bound),
        commands: plugin_commands(commands),
    }
}

/// A key in effect.
struct Bound {
    context: String,
    keys: String,
    /// The name of its action; `None` for a command line.
    action: Option<String>,
    /// The first word of a command line, when the registry still has it.
    word: Option<String>,
}

impl Bound {
    fn new(scope: &KeyScope, entry: &KeymapEntry) -> Self {
        let first = entry.description.split_whitespace().next();
        Self {
            context: context_name(scope),
            keys: entry.sequence.to_notation(),
            action: name_of_action(&entry.action),
            word: first
                .and_then(|word| word.strip_prefix(':'))
                .map(str::to_owned),
        }
    }

    /// What the key does, in Ruvi's words or those of the command's plugin.
    fn describe(&self, commands: &UserCommands) -> String {
        let Some(action) = &self.action else {
            // Only a name Ruvi knows: the user may have written anything.
            let known = self.word.as_deref().filter(|word| {
                find_command(word).is_some() || find_user_command(commands, word).is_some()
            });
            return known.map_or_else(|| USERS_OWN.to_owned(), |word| format!(":{word}"));
        };
        let default = default_rows().find(|row| row.action == action);
        let command = || commands.values().find(|c| c.id.as_str() == action);
        default
            .map(|row| row.desc.to_owned())
            .or_else(|| command().map(|c| c.desc.clone()))
            .unwrap_or_else(|| action.clone())
    }
}

/// The name `[keymaps]` gives to where `scope` is active.
fn context_name(scope: &KeyScope) -> String {
    let name = match scope {
        KeyScope::ModeFiletype { filetype, .. } => match filetype.as_str() {
            MAP_FILETYPE => MAP_CONTEXT,
            MAP_EDIT_FILETYPE => MAP_EDIT_CONTEXT,
            CHAT_FILETYPE => CHAT_CONTEXT,
            HOME_FILETYPE => HOME_CONTEXT,
            PULLS_FILETYPE => PULLS_CONTEXT,
            _ => return scope_label(scope, None),
        },
        // The only two popups with keys of their own.
        KeyScope::Popup(id) if *id == choose::FLOAT => choose::CONTEXT,
        KeyScope::Popup(_) => file_tree::CONTEXT,
        _ => return scope_label(scope, None),
    };
    name.to_owned()
}

/// The defaults that no longer do what the pages say, then the built-in Vim
/// keys that were turned off.
fn off(registry: &KeymapRegistry, bound: &[Bound]) -> Vec<HelpKey> {
    let default_keys = |row: &DefaultBinding| {
        KeySequence::parse_with(row.keys, registry.leaders())
            .map_or_else(|_| row.keys.to_owned(), |keys| keys.to_notation())
    };
    let mut off: Vec<HelpKey> = default_rows()
        .map(|row| (row, default_keys(row)))
        .filter(|(row, keys)| {
            !bound.iter().any(|b| {
                b.context == row.context
                    && b.keys == *keys
                    && b.action.as_deref() == Some(row.action)
            })
        })
        .map(|(row, keys)| HelpKey {
            context: row.context.to_owned(),
            keys,
            desc: row.desc.to_owned(),
        })
        .collect();
    for (scope, entry) in registry.disabled_entries() {
        let (context, keys) = (context_name(&scope), entry.sequence.to_notation());
        if !off.iter().any(|o| o.context == context && o.keys == keys) {
            off.push(HelpKey {
                context,
                keys,
                desc: String::new(),
            });
        }
    }
    off
}

/// The commands plugins added, named as Ruvi shows them.
fn plugin_commands(commands: &UserCommands) -> Vec<HelpCommand> {
    let command = |(name, command): (&String, &ruvi_modal::UserCommand)| HelpCommand {
        name: name.to_lowercase(),
        desc: command.desc.clone(),
        args: command
            .args
            .iter()
            .map(|arg| CommandArg {
                name: arg.text.clone(),
                desc: arg.detail.clone(),
            })
            .collect(),
    };
    commands.iter().map(command).collect()
}

#[cfg(test)]
#[path = "help_read_tests.rs"]
mod tests;
