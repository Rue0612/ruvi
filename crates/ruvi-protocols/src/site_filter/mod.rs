//! The only way out to the internet for a sandboxed plugin (decision 0057).
//!
//! [`SiteFilter`] listens on a Unix socket and tunnels `CONNECT site:443`
//! to the sites the user allowed, and nothing else. It never reads the TLS
//! inside a tunnel.

use std::sync::Arc;

#[cfg(unix)]
mod address;
#[cfg(unix)]
mod dial;
mod live;
#[cfg(unix)]
mod request;
#[cfg(unix)]
mod server;

/// Called when [`SiteFilter`] denies a connection or revokes a tunnel, with
/// the sanitized target host.
pub type OnDenied = Arc<dyn Fn(&str) + Send + Sync>;

pub use live::LiveSites;
#[cfg(unix)]
pub use server::SiteFilter;
