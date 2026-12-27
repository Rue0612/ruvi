//! Crossterm terminal backend (`use-dev-tty`), DEC 2026 frame serializer, and `SIGTSTP`.

pub mod osc52;
pub mod terminal;

pub use osc52::{encode_base64, encode_osc52, write_osc52};
pub use terminal::{
    CrosstermFrontend, FrameSerializer, map_crossterm_event, no_color_enabled,
    poll_crossterm_event, send_sigtstp,
};
