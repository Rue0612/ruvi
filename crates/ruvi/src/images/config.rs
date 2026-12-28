//! `[images]` of `config.toml`.

use serde::{Deserialize, Serialize};

/// Bytes of the largest image taken, what the model APIs accept.
const DEFAULT_MAX_BYTES: u64 = 5 * 1024 * 1024;

/// The system's own opener of files.
const OPENER: &str = if cfg!(target_os = "macos") {
    "open"
} else {
    "xdg-open"
};

/// Built-in macOS clipboard command: writes PNG bytes from the pasteboard
/// (converting TIFF to PNG when needed) to stdout using JXA.
const MACOS_PASTE_SCRIPT: &str = "\
ObjC.import('AppKit');\
(() => {\
const pb = $.NSPasteboard.generalPasteboard;\
let data = pb.dataForType($.NSPasteboardTypePNG);\
if (!data || data.isNil()) {\
const tiff = pb.dataForType($.NSPasteboardTypeTIFF);\
if (tiff && !tiff.isNil()) {\
const rep = $.NSBitmapImageRep.imageRepWithData(tiff);\
if (rep && !rep.isNil()) {\
data = rep.representationUsingTypeProperties($.NSBitmapImageFileTypePNG, $());\
}\
}\
}\
if (data && !data.isNil()) {\
$.NSFileHandle.fileHandleWithStandardOutput.writeData(data);\
}\
})();";

const MACOS_PASTE_COMMAND: &[&str] = &["osascript", "-l", "JavaScript", "-e", MACOS_PASTE_SCRIPT];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ImagesConfig {
    /// The key that pastes the copied image into a chat's text box (`<C-v>`).
    pub paste_key: String,
    /// Command that writes the copied image to its output (PNG, JPEG, GIF or
    /// WebP). The default is `osascript` on macOS, `wl-paste` on Wayland, and
    /// `xclip` otherwise; `[]` turns pasting off.
    pub paste: Vec<String>,
    /// Command that opens an image; `{path}` is its file (`xdg-open`, or
    /// `open` on macOS).
    pub open: Vec<String>,
    /// Bytes of the largest image taken (5 MiB).
    pub max_bytes: u64,
}

impl Default for ImagesConfig {
    fn default() -> Self {
        let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
        Self {
            paste_key: "<C-v>".to_owned(),
            paste: paste_command(cfg!(target_os = "macos"), wayland)
                .map(str::to_owned)
                .collect(),
            open: vec![OPENER.to_owned(), "{path}".to_owned()],
            max_bytes: DEFAULT_MAX_BYTES,
        }
    }
}

fn paste_command(macos: bool, wayland: bool) -> impl Iterator<Item = &'static str> {
    let command: &[&str] = if macos {
        MACOS_PASTE_COMMAND
    } else if wayland {
        &["wl-paste", "--type", "image/png"]
    } else {
        &["xclip", "-selection", "clipboard", "-t", "image/png", "-o"]
    };
    command.iter().copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paste_command_selects_macos_wayland_and_x11_defaults() {
        let macos: Vec<&str> = paste_command(true, false).collect();
        assert_eq!(macos[0], "osascript");
        assert_eq!(macos[1..4], ["-l", "JavaScript", "-e"]);
        assert_eq!(paste_command(true, true).collect::<Vec<_>>(), macos);

        assert_eq!(
            paste_command(false, true).collect::<Vec<_>>(),
            ["wl-paste", "--type", "image/png"]
        );
        assert_eq!(
            paste_command(false, false).collect::<Vec<_>>(),
            ["xclip", "-selection", "clipboard", "-t", "image/png", "-o"]
        );
    }

    #[test]
    fn default_config_matches_host_platform() {
        let config = ImagesConfig::default();
        if cfg!(target_os = "macos") {
            assert_eq!(config.paste.first().map(String::as_str), Some("osascript"));
            assert_eq!(config.open.first().map(String::as_str), Some("open"));
        } else {
            let expected = if std::env::var_os("WAYLAND_DISPLAY").is_some() {
                "wl-paste"
            } else {
                "xclip"
            };
            assert_eq!(config.paste.first().map(String::as_str), Some(expected));
            assert_eq!(config.open.first().map(String::as_str), Some("xdg-open"));
        }
    }
}
