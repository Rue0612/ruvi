//! Crossterm terminal backend (`use-dev-tty`), DEC 2026 frame serializer, and `SIGTSTP`.

pub mod terminal;

pub use terminal::{
    CrosstermFrontend, FrameSerializer, map_crossterm_event, no_color_enabled,
    poll_crossterm_event, send_sigtstp,
};
