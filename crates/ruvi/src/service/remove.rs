//! Removing plugins: their services end first.

use ruvi_core::packages::PackageError;
use ruvi_core::packages::manager::{Change, Kind, Manager, Outcome, Report};
use ruvi_core::packages::services::{installed, service_dir};

use super::Services;

impl Services {
    /// Removes the packages `names` of `kind`: a plugin after its services
    /// ended, in every project. One whose services can't be ended stays, whole.
    ///
    /// # Errors
    /// Only when `packages.lock` cannot be read or written.
    pub fn remove(
        &self,
        manager: &Manager<'_>,
        kind: Kind,
        names: &[String],
    ) -> Result<Report, PackageError> {
        if kind != Kind::Plugin {
            return manager.remove(kind, names);
        }
        let mut report = Report::default();
        for name in names {
            // Held until the plugin is gone, or a window could start one again.
            // A plugin that is broken can still have some that run, and so can
            // one whose newest version has no service any more.
            let plugins_dir = self.paths.plugins_dir();
            let had_one = service_dir(&plugins_dir, name).exists();
            let without = !had_one && matches!(installed(&plugins_dir, name), Ok(None));
            let held = (!without).then(|| self.process.hold(name)).transpose();
            let _held = match held {
                Ok(held) => held,
                Err(message) => {
                    report.changes.push(Change {
                        kind,
                        name: name.clone(),
                        outcome: Outcome::Failed(PackageError::Plugin {
                            name: name.clone(),
                            message: format!("cannot end its service: {message}"),
                        }),
                    });
                    continue;
                }
            };
            let removed = manager.remove(kind, std::slice::from_ref(name))?;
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
}
