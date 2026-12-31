//! Terminal backend on `termina`, DEC 2026 frame serializer, and `SIGTSTP`.

mod doubtful_width;
pub mod terminal;

pub use terminal::{
    FrameSerializer, InputReader, TerminalFrontend, map_terminal_event, no_color_enabled,
    send_sigtstp,
};
