//! The parts of the event loop that live outside `main.rs`: services
//! started after the first frame, carrying out actions, per-buffer
//! services, terminal input and the mouse.

pub(crate) mod actions;
pub(crate) mod buffers;
pub(crate) mod input;
pub(crate) mod mouse;
pub(crate) mod services;
