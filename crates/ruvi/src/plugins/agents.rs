//! `:Agent`: one git worktree and branch per AI agent (`:help agents`).
//!
//! `:Agent new {name}` creates a worktree on a new `ruvi/agent/{name}-{n}`
//! branch, outside the project; `:Agent list`, `:Agent remove {id}` and
//! `:Agent discard {id}` manage them. The git work lives in
//! [`ruvi_core::worktrees`]; this plugin parses the command and runs it on a
//! worker thread, so a large checkout never freezes the editor. Results come
//! back as status messages.
//!
//! Nothing runs until `:Agent` is used: the plugin is created on the first
//! command.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use ruvi_core::worktrees::{AgentWorktree, WorktreeError, WorktreeStore};
use ruvi_modal::{AGENT_COMMAND_PREFIX, CommandId};

use crate::plugin::{HostRequest, LoadOn, Plugin, PluginContext, PluginSpec};

/// Name of the plugin.
pub const PLUGIN_NAME: &str = "agents";
/// Prefix of the commands this plugin handles.
const COMMAND_PREFIX: &str = "agents";
/// Prefix of every message this plugin shows.
const MESSAGE_PREFIX: &str = "Agent";
/// Prefix that marks a message as a warning.
const WARN: &str = "WARN";

/// Shows a status message; callable from the worker thread.
pub type Notify = Arc<dyn Fn(String) + Send + Sync>;

/// Lifecycle spec: loaded on the first `:Agent` command.
pub fn plugin_spec(project_root: PathBuf, data_dir: PathBuf, notify: Notify) -> PluginSpec {
    PluginSpec {
        name: PLUGIN_NAME,
        load_on: LoadOn::Lazy,
        events: &[],
        command_prefix: Some(COMMAND_PREFIX),
        factory: Box::new(move || {
            Box::new(Agents {
                project_root,
                data_dir,
                notify,
                busy: Arc::new(AtomicBool::new(false)),
            })
        }),
    }
}

/// One `:Agent` subcommand.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Subcommand {
    /// Create a worktree for this agent name.
    New(String),
    /// Show every agent worktree.
    List,
    /// Remove a worktree and its branch, only if no work would be lost.
    Remove(String),
    /// Remove a worktree and its branch, throwing away its changes.
    Discard(String),
}

/// Parses the text after `:Agent`. No subcommand means `list`.
fn parse(args: &str) -> Result<Subcommand, String> {
    let mut words = args.split_whitespace();
    let sub = words.next().unwrap_or("list");
    let arg = words.next();
    if words.next().is_some() {
        return Err(format!("too many arguments: {args}"));
    }
    let need = |what: &str| arg.map(str::to_owned).ok_or(format!("{sub} needs {what}"));
    match sub {
        "new" => need("an agent name").map(Subcommand::New),
        "list" if arg.is_none() => Ok(Subcommand::List),
        "remove" => need("an agent id").map(Subcommand::Remove),
        "discard" => need("an agent id").map(Subcommand::Discard),
        _ => Err(format!(
            "unknown subcommand `{args}` (new, list, remove, discard)"
        )),
    }
}

/// One-line summary of the agent worktrees.
fn list_text(list: &[AgentWorktree]) -> String {
    if list.is_empty() {
        return format!("{MESSAGE_PREFIX}: no agent worktrees");
    }
    let items: Vec<String> = list
        .iter()
        .map(|w| {
            if w.missing {
                format!("{} (worktree gone, branch kept)", w.id)
            } else {
                w.id.clone()
            }
        })
        .collect();
    format!("{MESSAGE_PREFIX}: {}", items.join(", "))
}

/// Runs `sub` against the repository of `project_root`; returns the message
/// to show.
fn run(sub: &Subcommand, project_root: &std::path::Path, data_dir: &std::path::Path) -> String {
    let result = WorktreeStore::open(project_root, data_dir).and_then(|store| match sub {
        Subcommand::New(name) => store.create(name).map(|w| {
            format!(
                "{MESSAGE_PREFIX} {}: worktree {} on branch {}",
                w.id,
                w.path.display(),
                w.branch
            )
        }),
        Subcommand::List => store.list().map(|l| list_text(&l)),
        Subcommand::Remove(id) | Subcommand::Discard(id) => store
            .remove(id, matches!(sub, Subcommand::Discard(_)))
            .map(|w| format!("{MESSAGE_PREFIX} {}: removed", w.id)),
    });
    result.unwrap_or_else(|e: WorktreeError| format!("{WARN}: {MESSAGE_PREFIX}: {e}"))
}

/// The built-in `:Agent` feature.
pub struct Agents {
    project_root: PathBuf,
    data_dir: PathBuf,
    notify: Notify,
    /// `true` while a git job runs; one job at a time.
    busy: Arc<AtomicBool>,
}

impl Plugin for Agents {
    fn name(&self) -> &'static str {
        PLUGIN_NAME
    }

    fn handle_command(&mut self, cmd: &CommandId, cx: &mut PluginContext<'_>) -> bool {
        let Some(args) = cmd.as_str().strip_prefix(AGENT_COMMAND_PREFIX) else {
            return false;
        };
        let sub = match parse(args) {
            Ok(sub) => sub,
            Err(e) => {
                cx.request(HostRequest::Message(format!(
                    "{WARN}: {MESSAGE_PREFIX}: {e}"
                )));
                return true;
            }
        };
        if self.busy.swap(true, Ordering::AcqRel) {
            cx.request(HostRequest::Message(format!(
                "{WARN}: {MESSAGE_PREFIX}: busy, try again when the last command ends"
            )));
            return true;
        }
        let (root, data) = (self.project_root.clone(), self.data_dir.clone());
        let (notify, busy) = (Arc::clone(&self.notify), Arc::clone(&self.busy));
        std::thread::spawn(move || {
            let message = run(&sub, &root, &data);
            busy.store(false, Ordering::Release);
            notify(message);
        });
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_subcommands() {
        assert_eq!(parse(""), Ok(Subcommand::List), "bare :Agent lists");
        assert_eq!(parse("list"), Ok(Subcommand::List));
        assert_eq!(parse("new claude"), Ok(Subcommand::New("claude".into())));
        assert_eq!(parse("remove a-1"), Ok(Subcommand::Remove("a-1".into())));
        assert_eq!(parse("discard a-1"), Ok(Subcommand::Discard("a-1".into())));
        for bad in ["new", "remove", "list x", "new a b", "start a"] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn list_text_marks_missing_worktrees() {
        let w = |id: &str, missing| AgentWorktree {
            id: id.into(),
            path: PathBuf::from(id),
            branch: format!("ruvi/agent/{id}"),
            missing,
        };
        assert_eq!(list_text(&[]), "Agent: no agent worktrees");
        assert_eq!(
            list_text(&[w("a-1", false), w("b-1", true)]),
            "Agent: a-1, b-1 (worktree gone, branch kept)"
        );
    }

    #[test]
    fn errors_become_warnings() {
        let tmp = tempfile::tempdir().unwrap();
        let msg = run(&Subcommand::List, tmp.path(), tmp.path());
        assert!(
            msg.starts_with("WARN: Agent: not a git repository"),
            "{msg}"
        );
    }
}
