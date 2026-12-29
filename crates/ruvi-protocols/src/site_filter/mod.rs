//! The only way out to the internet for a sandboxed plugin (decision 0057).
//!
//! [`SiteFilter`] listens on a Unix socket and tunnels `CONNECT site:443`
//! to the sites the user allowed, and nothing else. It never reads the TLS
//! inside a tunnel.

#[cfg(unix)]
mod address;
#[cfg(unix)]
mod dial;
mod live;
#[cfg(unix)]
mod request;
#[cfg(unix)]
mod server;

pub use live::LiveSites;
#[cfg(unix)]
pub use server::SiteFilter;
