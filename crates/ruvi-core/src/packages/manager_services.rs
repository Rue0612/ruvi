//! The part of [`Manager`] that looks after the files of plugins' services,
//! kept apart so `manager.rs` stays small.

use super::super::services;
use super::super::{PackageError, store};
use super::{Kind, Manager, Outcome};

impl Manager<'_> {
    /// Deletes the versions of `plugin`'s service that nobody needs. The
    /// installed one, the one a rollback goes to and those in `keep` (the one
    /// that is running) stay.
    ///
    /// It is here because it needs the package lock: without it, a version
    /// that another Ruvi is installing could go.
    ///
    /// # Errors
    /// [`PackageError::Install`] when a directory can't be read or deleted.
    pub fn prune_services(&self, plugin: &str, keep: &[String]) -> Result<(), PackageError> {
        services::prune(&self.dirs.plugins, plugin, keep).map_err(|e| failed(plugin, &e))
    }

    /// Deletes the plugin's service, then moves the plugin to the
    /// previous-version slot. In this order a failure leaves the plugin
    /// installed, and the removal can be repeated.
    pub(super) fn remove_plugin(&self, name: &str) -> Result<bool, PackageError> {
        services::remove(&self.dirs.plugins, name)
            .and_then(|()| store::remove(&self.dirs.plugins, name))
            .map_err(|e| failed(name, &e))
    }

    /// Swaps in the previous version. A removal deleted the files of the
    /// plugin's service, so they come back first: without them, nothing
    /// changes.
    pub(super) fn restore_previous(&self, kind: Kind, name: &str) -> Result<bool, PackageError> {
        let root = self.dirs.root(kind);
        if kind == Kind::Plugin {
            let previous = store::prev_path(root, name);
            if services::is_incomplete(root, &previous, name) {
                services::restore(root, &previous, name)?;
            }
        }
        store::restore_previous(root, name).map_err(|e| failed(name, &e))
    }

    /// The outcome for a plugin that is at the right version already, after
    /// putting back the files of its service that are gone.
    pub(super) fn up_to_date(
        &self,
        name: &str,
        label: String,
        on_progress: &mut dyn FnMut(Kind, &str),
    ) -> Outcome {
        let root = &self.dirs.plugins;
        let package = root.join(name);
        if !services::is_incomplete(root, &package, name) {
            return Outcome::UpToDate(label);
        }
        on_progress(Kind::Plugin, name);
        match services::restore(root, &package, name) {
            Ok(()) => Outcome::Installed(label),
            Err(e) => Outcome::Failed(e),
        }
    }
}

fn failed(name: &str, error: &std::io::Error) -> PackageError {
    PackageError::Install {
        name: name.to_owned(),
        message: error.to_string(),
    }
}

#[cfg(test)]
#[path = "manager_services_tests.rs"]
mod tests;
