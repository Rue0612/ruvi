//! Debug Adapter Protocol (DAP) client, for `codelldb` (T5.1, decision 0059).
//!
//! - [`message`]: requests, responses and events as JSON.
//! - [`connection`]: request routing over a [`crate::codec`] framed stream.
//! - [`session`]: one program being debugged, only in a trusted folder.
//! - [`evaluate`]: expressions that wait for the user's yes.
//! - [`worker`]: a session on its own thread, for the editor.
//! - [`types`]: the parts of the schema that Ruvi uses.

pub mod connection;
pub mod evaluate;
pub mod message;
pub mod session;
pub mod types;
pub mod worker;

#[cfg(test)]
mod connection_tests;
#[cfg(test)]
mod session_tests;
#[cfg(test)]
mod test_adapter;

pub use connection::{Connection, EventReceiver, PendingResponse, RequestError};
pub use evaluate::{ApprovedExpression, ExpressionQuestion};
pub use message::Event;
pub use session::{FileBreakpoints, Session, SessionEvents, StartError, Started, Step};
