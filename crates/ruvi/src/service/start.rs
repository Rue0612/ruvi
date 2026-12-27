//! `service/start`, from the window's side: finds out whether the service may
//! run, and asks `ruvi --services` to run it.

use ruvi_core::plugin_env::plugin_env;
use ruvi_core::sandbox::ProjectRoot;
use ruvi_protocols::plugin::ServiceStartResult;

use super::{Question, Services, with_disk};
use crate::services_process::SERVICES_FLAG;

/// What came of [`Services::start`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Start {
    /// The service runs.
    Ready(ServiceStartResult),
    /// Nothing started: the user has to say yes first.
    Ask(Question),
}

impl Services {
    /// Makes sure that the service of `plugin` runs for the folder `opened`.
    ///
    /// `ruvi --services` finds all of it out again, from the same files. Here
    /// it is for the user: a service that can't run or needs a yes says so
    /// before any process starts.
    ///
    /// # Errors
    /// Why it doesn't run, for the user.
    pub(crate) fn start(&self, plugin: &str, opened: &ProjectRoot) -> Result<Start, String> {
        let (services, name, folder) = (self.clone(), plugin.to_owned(), opened.clone());
        let found = with_disk(move || {
            let path_var = std::env::var_os("PATH");
            services.find(&name, &folder, path_var.as_deref())
        })?;
        if !found.is_allowed {
            return Ok(Start::Ask(found.question()));
        }
        let process = |err: String| format!("ruvi {SERVICES_FLAG}: {err}");
        self.process.start().map_err(process)?;
        let env = plugin_env(std::env::vars_os(), &found.access.env);
        self.process.run(plugin, opened, env).map(Start::Ready)
    }
}
