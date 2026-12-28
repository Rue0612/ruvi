//! Makes the sandboxes that a plugin's service asks for (decision 0068).
//!
//! [`SandboxBroker`] belongs to one service. It gets each connection whose
//! first line is `sandbox/run`, checks the request against what the service
//! has (`ruvi_core::sandbox::ServiceGrants`), and starts bubblewrap for it.
//! It hands the program's pipes over ([`ProgramFiles`]) without reading them: nothing an agent
//! says reaches the process that has the user's rights.

mod broker;
mod handover;
mod running;

pub use broker::{MAX_SANDBOXES, SandboxBroker};
pub use handover::ProgramFiles;
pub use running::{Namespace, Running, namespace_of, spawn_with_files};
