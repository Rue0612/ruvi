//! `[plugin.<name>.service]` of `config.toml`.

use std::num::NonZeroU32;

use serde::{Deserialize, Serialize};

use crate::packages::{PackageError, services};
use crate::plugin_api::Capability;
use crate::sandbox::Limits;

/// `[plugin.<name>.service]`: what the user gives the plugin's service. It is
/// apart from what the plugin itself gets: neither has the other's.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ServiceSpec {
    /// Capabilities the service gets, among
    /// [`services::SERVICE_CAPABILITIES`] and only those that its
    /// `ruvi-plugin.toml` requests.
    #[serde(default)]
    pub allow: Vec<Capability>,
    /// The most memory it may use, in MB, in place of [`Limits::SERVICE`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_mb: Option<NonZeroU32>,
    /// The most processor time it may use, in cores, in place of
    /// [`Limits::SERVICE`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_cores: Option<NonZeroU32>,
}

impl ServiceSpec {
    /// The most that it may use.
    #[must_use]
    pub fn limits(&self) -> Limits {
        Limits::SERVICE.or(self.memory_mb, self.cpu_cores)
    }

    pub(super) fn validate(&self, plugin: &str, table: &str) -> Result<(), PackageError> {
        services::check_capabilities(&self.allow).map_err(|e| PackageError::Plugin {
            name: plugin.to_owned(),
            message: format!("{table}.allow: {e}"),
        })
    }
}
