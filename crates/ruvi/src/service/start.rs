//! `service/start`, from the window's side: finds out whether the service may
//! run, and asks `ruvi --services` to run it.

use ruvi_core::plugin_env::plugin_env;
use ruvi_core::sandbox::ProjectRoot;
use ruvi_protocols::plugin::ServiceStartResult;

use super::{Services, with_disk};
use crate::services_process::SERVICES_FLAG;

/// Ends the reason why none starts, when an earlier one is at work.
const STILL_RUNS: &str = ". The one that already runs keeps what it had until its work ends";

impl Services {
    /// Makes sure that the service of `plugin` runs for the folder `opened`.
    ///
    /// `ruvi --services` finds all of it out again, from the same files. Here
    /// it is for the user: a service that can't run says so before any process
    /// starts.
    ///
    /// # Errors
    /// Why it doesn't run, for the user.
    pub(crate) fn start(
        &self,
        plugin: &str,
        opened: &ProjectRoot,
    ) -> Result<ServiceStartResult, String> {
        let (services, name, folder) = (self.clone(), plugin.to_owned(), opened.clone());
        let found = with_disk(move || {
            let path_var = std::env::var_os("PATH");
            services
                .find(&name, &folder, path_var.as_deref())
                .map_err(|refused| {
                    let socket = services.process.client_socket(&name, &folder);
                    let runs = socket.is_some_and(|socket| socket.exists());
                    let old = if runs { STILL_RUNS } else { "" };
                    format!("{refused}{old}")
                })
        })?;
        let process = |err: String| format!("ruvi {SERVICES_FLAG}: {err}");
        self.process.start().map_err(process)?;
        let env = plugin_env(std::env::vars_os(), &found.access.env);
        self.process.run(plugin, opened, env)
    }
}
