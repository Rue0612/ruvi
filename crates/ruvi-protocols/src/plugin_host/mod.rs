//! Runs external plugins: starts them when they are used, restarts them when
//! they crash, and gives up on the ones that crash too often.
//!
//! The editor thread talks to a [`PluginHost`]. Nothing runs until a plugin
//! is used: [`PluginHost::new`] and [`PluginHost::register`] only record
//! what exists, and the supervisor thread (with its own small tokio runtime)
//! starts on the first command, activation or matching event. Each plugin is
//! one task, so a slow or hung plugin never delays another.
//!
//! # Life of a plugin
//!
//! - **Idle**: registered, not running.
//! - **Starting** → **Running**: the process was spawned and answered
//!   `initialize` ([`Session::start`]).
//! - **Backoff**: it crashed (the process ended, or it failed to start).
//!   The next use after the backoff starts it again; a use before that is
//!   refused with a message saying how long to wait. There is no timer: an
//!   unused plugin costs nothing.
//! - **Quarantined**: it crashed more than `max_restarts` times inside the
//!   restart window ([`RestartPolicy`]). It is not started again until
//!   [`PluginHost::reset`].
//!
//! # Seams for the rest of the plugin API
//!
//! A call from a plugin is checked here (unknown method, missing capability)
//! and then handed to the editor thread as a [`HostCall`] in
//! [`PluginHost::poll`]; the editor answers it with [`HostCall::respond`].
//! `ui/*`, `editor/*` and `packages/*` are served by adding a handler for the
//! method on the editor side; this module does not change.

mod actor;
mod group;
mod health;
mod launch;
mod options;
mod pulls;
mod pump;
mod session;
#[cfg_attr(not(unix), path = "site_gate_absent.rs")]
mod site_gate;
mod supervisor;

pub use health::{Gate, Health, Verdict};
pub use launch::Launch;
pub use options::{
    DEFAULT_BACKOFF_INITIAL, DEFAULT_BACKOFF_MAX, DEFAULT_MAX_RESTARTS, DEFAULT_REQUEST_TIMEOUT,
    DEFAULT_RESTART_WINDOW, DEFAULT_SHUTDOWN_TIMEOUT, DEFAULT_STARTUP_TIMEOUT, HostOptions,
    RestartPolicy,
};
pub use pulls::Commented;
pub use session::{Session, StartError};
pub use supervisor::{HostCall, HostEvent, PluginDef, PluginHost, PluginState, PluginStatus};

#[cfg(all(test, unix))]
mod tests;
