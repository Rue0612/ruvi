//! `[images]` of `config.toml`.

use serde::{Deserialize, Serialize};

/// Bytes of the largest image taken, what the model APIs accept.
const DEFAULT_MAX_BYTES: u64 = 5 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ImagesConfig {
    /// The key that pastes the copied image into a chat's text box (`<C-v>`).
    pub paste_key: String,
    /// Command that writes the copied image to its output, as PNG. The
    /// default is `wl-paste` on Wayland and `xclip` otherwise; `[]` turns
    /// pasting off.
    pub paste: Vec<String>,
    /// Bytes of the largest image taken (5 MiB).
    pub max_bytes: u64,
}

impl Default for ImagesConfig {
    fn default() -> Self {
        let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
        Self {
            paste_key: "<C-v>".to_owned(),
            paste: paste_command(wayland).map(str::to_owned).collect(),
            max_bytes: DEFAULT_MAX_BYTES,
        }
    }
}

fn paste_command(wayland: bool) -> impl Iterator<Item = &'static str> {
    let command: &[&str] = if wayland {
        &["wl-paste", "--type", "image/png"]
    } else {
        &["xclip", "-selection", "clipboard", "-t", "image/png", "-o"]
    };
    command.iter().copied()
}
