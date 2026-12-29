//! Asking a plugin for the open pull requests of a repository
//! (`pull-request/list`, decision 0092).

use std::sync::Arc;
use std::time::Duration;

use super::actor::Msg;
use super::supervisor::{HostEvent, Out, PluginHost};
use crate::lsp::connection::{Connection, RequestError};
use crate::plugin::{
    Capability, MAX_LISTED_PULLS, PullRequestListParams, PullRequestListResult, methods,
};

impl PluginHost {
    /// Asks `plugin` for the open pull requests of a repository, starting it
    /// if needed. The answer arrives as [`HostEvent::PullsListed`]. A plugin
    /// without the permission isn't told the repository.
    pub fn list_pulls(&mut self, plugin: &str, params: PullRequestListParams) {
        let needed = Capability::PullRequests;
        if self.is_granted(plugin, needed) {
            return self.tell(plugin, Msg::ListPulls(params));
        }
        let why = format!("Plugin {plugin} may not list them: it has no \"{needed}\"");
        self.out.pulls(plugin, params, Err(why));
    }
}

impl Out {
    /// Hands the outcome of a [`PluginHost::list_pulls`] to the editor.
    pub(super) fn pulls(
        &self,
        plugin: &str,
        params: PullRequestListParams,
        result: Result<PullRequestListResult, String>,
    ) {
        self.send(HostEvent::PullsListed {
            plugin: plugin.to_owned(),
            params,
            result,
        });
    }
}

/// Asks the running plugin `name`, and hands on what it answers.
pub(super) async fn ask(
    name: String,
    conn: Arc<Connection>,
    params: PullRequestListParams,
    timeout: Duration,
    out: Out,
) {
    let value = serde_json::to_value(&params).unwrap_or_default();
    let asked = conn.request(methods::PULL_REQUEST_LIST, Some(value));
    let result = match tokio::time::timeout(timeout, asked).await {
        Err(_) => {
            let limit = timeout.as_secs();
            Err(format!("Plugin {name} did not answer in {limit}s"))
        }
        // It wrote this for the user.
        Ok(Err(RequestError::Server(why))) => Err(why.message),
        Ok(Err(why)) => Err(format!("Plugin {name}: {why}")),
        Ok(Ok(value)) => serde_json::from_value::<PullRequestListResult>(value)
            .map_err(|why| format!("Plugin {name} answered with something else: {why}")),
    };
    let result = result.map(|mut list| {
        list.more |= list.pulls.len() > MAX_LISTED_PULLS;
        list.pulls.truncate(MAX_LISTED_PULLS);
        list
    });
    out.pulls(&name, params, result);
}
