//! Terminal backend on `termina`, DEC 2026 frame serializer, and `SIGTSTP`.

mod doubtful_width;
pub mod osc52;
pub mod terminal;

pub use osc52::{encode_base64, encode_osc52, write_osc52};
pub use terminal::{
    FrameSerializer, InputReader, TerminalFrontend, map_terminal_event, no_color_enabled,
    send_sigtstp,
};
