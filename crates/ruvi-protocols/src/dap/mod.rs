//! Debug Adapter Protocol (DAP) client, for `codelldb` (T5.1, decision 0059).
//!
//! - [`message`]: requests, responses and events as JSON.
//! - [`connection`]: request routing over a [`crate::codec`] framed stream.

pub mod connection;
pub mod message;

#[cfg(test)]
mod connection_tests;

pub use connection::{Connection, EventReceiver, PendingResponse, RequestError};
pub use message::Event;
