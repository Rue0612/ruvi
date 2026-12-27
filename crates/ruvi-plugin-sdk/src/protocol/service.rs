//! A plugin's service: a program of its own that runs outside the sandbox and
//! goes on after Ruvi closes (`service/start`).

use serde::{Deserialize, Serialize};

/// `service/start` result (Ruvi → plugin). The call has no parameters: what
/// runs is the `[service]` of the installed `ruvi-plugin.toml`, never the
/// plugin's choice.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceStartResult {
    /// Where the service stands now.
    pub state: ServiceState,
    /// Whether the service that runs is of another version than the
    /// installed one, so it should end and start again.
    pub update_pending: bool,
}

/// Where a plugin's service stands after `service/start`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ServiceState {
    /// Ruvi started it now, and it answers.
    Started,
    /// It was already running.
    Running,
    /// The user said no, so it isn't running.
    Declined,
}
