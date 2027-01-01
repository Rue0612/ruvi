//! The list of pull requests in the event loop (decision 0092): it looks for
//! the project's repository without stopping the editor, asks the plugin, and
//! gets the code of the pull request the user chose.

use std::path::Path;
use std::sync::mpsc::channel;

use ruvi_core::pull_request::Destination;

use super::pull_read::{NO_PROJECT, NOT_ON_GITHUB, get_listed};
use crate::external_plugins::pull_list::Project;
use crate::external_plugins::pull_list_actions::PullListCommand;
use crate::*;

/// Runs command `id` of the list. Returns the message to show, if any.
pub(super) fn command(
    id: &str,
    editor: &mut EditorState,
    services: &mut RuntimeServices,
) -> Option<String> {
    let ui = services.externals.as_mut()?.plugin_ui_mut();
    match ui.pull_list_command(id, editor) {
        PullListCommand::Done(message) => message,
        PullListCommand::Review(wanted) => Some(get_listed(*wanted, editor, services)),
    }
}

fn project_in(folder: &Path) -> Result<Project, String> {
    let found = Destination::find(folder).ok_or(NOT_ON_GITHUB)?;
    Ok(Project {
        repository: found.readable()?.to_owned(),
        base: found.base,
    })
}

/// Goes on with a list that waits: looks for the project, then asks the
/// plugin. The answer comes with what the plugins did.
pub(super) fn tick(services: &mut RuntimeServices) {
    let Some(externals) = services.externals.as_mut() else {
        return;
    };
    let pulls = &mut externals.plugin_ui_mut().pulls;
    if pulls.wants_project() {
        let folder = services.late_plugins.folder().map(Path::to_path_buf);
        let (sender, finding) = channel();
        pulls.wait_for(finding);
        let wake = services.event_tx.clone();
        std::thread::spawn(move || {
            let project = folder.ok_or_else(|| NO_PROJECT.to_owned());
            // Nobody waits any more when the list closed.
            let _ = sender.send(project.and_then(|folder| project_in(&folder)));
            let _ = wake.send(AppEvent::Redraw);
        });
    }
    if let Some(project) = pulls.take_project()
        && let Some((plugin, params)) = pulls.found(project)
    {
        externals.list_pulls(&plugin, params);
    }
}

#[cfg(test)]
#[path = "pull_list_tests.rs"]
mod tests;
