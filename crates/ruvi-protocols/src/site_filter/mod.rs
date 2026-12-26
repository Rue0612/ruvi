//! The only way out to the internet for a sandboxed plugin (decision 0056).
//!
//! [`SiteFilter`] listens on a Unix socket and tunnels `CONNECT site:443`
//! to the sites the user allowed, and nothing else. It never reads the TLS
//! inside a tunnel.

mod address;
mod request;
mod server;

pub use server::SiteFilter;
