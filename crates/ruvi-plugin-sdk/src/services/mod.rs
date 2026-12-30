//! What a plugin's service and Ruvi say to each other over the service's
//! private socket (`:help plugin-service-sandboxes`).
//!
//! Every connection has one job, named by its first line. A line is one JSON
//! object with a `method` and ends in `\n`; open files travel beside the line
//! they belong to.

mod sandbox;
mod sign_in;

#[cfg(all(feature = "services", target_os = "linux"))]
mod client;
#[cfg(all(feature = "services", target_os = "linux"))]
mod lines;
#[cfg(all(feature = "services", target_os = "linux"))]
mod sign_in_port;

#[cfg(all(feature = "services", target_os = "linux"))]
pub use client::{AtWork, Files, Sandbox, StartError, WaitError};
#[cfg(all(feature = "services", target_os = "linux"))]
pub use lines::{Line, Lines, MAX_DESCRIPTORS, MAX_LINE_LEN, Wait, send_line};
pub use sandbox::{Limits, Mount, SandboxAnswer, SandboxRequest, ServiceEvent, ServiceRequest};
pub use sign_in::{SignInAnswer, SignInListen};
#[cfg(all(feature = "services", target_os = "linux"))]
pub use sign_in_port::SignInPort;

/// Environment variable of a service that names its socket.
pub const SERVICES_ENV: &str = "RUVI_SERVICES";
