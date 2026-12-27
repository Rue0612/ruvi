//! Removing plugins: their service ends first.

use std::time::Instant;

use ruvi_core::packages::PackageError;
use ruvi_core::packages::manager::{Change, Kind, Manager, Outcome, Report};
use ruvi_core::packages::plugins::PluginSpec;
use ruvi_core::packages::services::{Service, installed};

use super::Services;
use super::launch::{kill, program_name, wait};

impl Services {
    /// Removes the packages `names` of `kind`: a plugin after its service
    /// ended. One whose service can't be ended stays, whole. `specs` are the plugins of
    /// `config.toml`.
    ///
    /// # Errors
    /// Only when `packages.lock` cannot be read or written.
    pub fn remove(
        &self,
        manager: &Manager<'_>,
        kind: Kind,
        names: &[String],
        specs: &[PluginSpec],
    ) -> Result<Report, PackageError> {
        if kind != Kind::Plugin {
            return manager.remove(kind, names);
        }
        let mut report = Report::default();
        for name in names {
            let spec = specs.iter().find(|spec| spec.name == *name);
            let env = spec.map_or(&[][..], |spec| &spec.env);
            // Held until the plugin is gone, or a window could start it again.
            let stopped = self
                .turn(name)
                .and_then(|turn| self.stop(name, env).map(|()| turn));
            let _turn = match stopped {
                Ok(turn) => turn,
                Err(message) => {
                    report.changes.push(Change {
                        kind,
                        name: name.clone(),
                        outcome: Outcome::Failed(PackageError::Plugin {
                            name: name.clone(),
                            message: format!("its service still runs: {message}"),
                        }),
                    });
                    continue;
                }
            };
            let removed = manager.remove(kind, std::slice::from_ref(name))?;
            if !removed.failed()
                && let Err(err) = self.forget(name)
            {
                tracing::warn!(target: "ruvi::plugin", "{name}: {err}");
            }
            report.changes.extend(removed.changes);
        }
        Ok(report)
    }

    /// Where the data of the removed `plugin` stays, if it has any, as a
    /// sentence to put after another.
    #[must_use]
    pub fn kept_data(&self, plugin: &str) -> Option<String> {
        let data = self.paths.plugin_data_dir(plugin);
        data.is_dir()
            .then(|| format!(" Its data stays in {}", data.display()))
    }

    /// Ends the service of `plugin`, if it may run and Ruvi may end it.
    fn stop(&self, plugin: &str, env: &[String]) -> Result<(), String> {
        // Without its files there is nothing that could end it, and a broken
        // plugin must stay removable.
        let Ok(Some(service)) = installed(&self.paths.plugins_dir(), plugin) else {
            return Ok(());
        };
        // The socket alone doesn't tell whether it runs: the plugin can write
        // its directory, and delete or replace it.
        let started = self.started_file(plugin).exists();
        if !started && self.answers(plugin, &service) != Ok(true) {
            return Ok(());
        }
        // Nothing of a repository without a yes runs, its stop command neither.
        if !self.is_allowed(plugin, &service.url) {
            return if started && self.answers(plugin, &service)? {
                Err(
                    "it was started from another repository; end it, then remove the plugin again"
                        .to_owned(),
                )
            } else {
                Ok(())
            };
        }
        match self.run_stop(plugin, &service, env) {
            // It had ended by itself.
            Err(_) if self.answers(plugin, &service) == Ok(false) => Ok(()),
            result => result,
        }
    }

    fn run_stop(&self, plugin: &str, service: &Service, env: &[String]) -> Result<(), String> {
        let mut child = self.spawn(plugin, &service.stop, env)?;
        let name = program_name(&service.stop);
        let ended = wait(&mut child, Instant::now() + self.limits.stop);
        match ended.map_err(|err| err.to_string())? {
            Some(status) if status.success() => Ok(()),
            Some(status) => {
                Err(self.explain(plugin, &format!("{name} could not stop it ({status})")))
            }
            None => {
                kill(child);
                let seconds = self.limits.stop.as_secs();
                Err(format!("{name} did not stop it in {seconds} s"))
            }
        }
    }
}
