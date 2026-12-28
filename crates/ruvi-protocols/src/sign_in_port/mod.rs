//! The port where the browser brings the answer of a sign-in to a plugin's
//! service.
//!
//! A sandboxed service has no port of the computer. [`SignInPorts`] opens one
//! for it, reads the browser's request itself, and gives the service only the
//! path and query. The browser gets a fixed page: nothing the service sends
//! ever reaches it, and none of the browser's cookies reach the service.

mod listener;
mod request;

pub use listener::SignInPorts;
