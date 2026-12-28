//! Image cards in a chat (decision 0060): the plugin names a file, Ruvi
//! reads what it is, and `<CR>` or a click opens it in the user's viewer.

use std::path::{Path, PathBuf};

use super::chat_tab::ChatTabs;
use crate::features::external_term::spawn_detached;
use crate::images::config::ImagesConfig;
use crate::images::info;

/// Replaced by the image's path in the `open` command.
const PATH_PLACEHOLDER: &str = "{path}";
/// The viewer starts here, not in a folder that isn't trusted.
const START_DIR: &str = "/";
const HINT: &str = "Enter: open in your viewer";
const NOT_AN_IMAGE: &str = "Cannot show this file: it is not a PNG, JPEG, GIF or WebP image";

/// The card of the image at `path`, and the path when it can be opened.
pub(super) fn card(path: &str, options: &ImagesConfig) -> (String, Option<PathBuf>) {
    let path = Path::new(path);
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let found = path
        .is_absolute()
        .then(|| info::inspect(path, options.max_bytes).ok())
        .flatten();
    match found {
        Some(found) => {
            let text = format!("{name} · {}\n{HINT}", found.summary());
            (text, Some(path.to_path_buf()))
        }
        None => (format!("{name}\n{NOT_AN_IMAGE}"), None),
    }
}

/// Opens `path` with the user's viewer, if it is still an image. Returns why
/// not.
pub(super) fn open(path: &Path, options: &ImagesConfig) -> Option<String> {
    // Looked at again: the file may have changed since the card was drawn.
    if info::inspect(path, options.max_bytes).is_err() {
        return Some(format!("WARN {NOT_AN_IMAGE}"));
    }
    let filled = (PATH_PLACEHOLDER, &*path.to_string_lossy());
    spawn_detached(&options.open, filled, Path::new(START_DIR))
        .err()
        .map(|err| {
            let program = options.open.first().map_or("viewer", String::as_str);
            format!("WARN could not start `{program}`: {err}")
        })
}

impl ChatTabs {
    /// Takes the `[images]` settings.
    pub(crate) fn set_image_options(&mut self, options: &ImagesConfig) {
        self.images.clone_from(options);
    }
}

#[cfg(test)]
#[path = "chat_images_tests.rs"]
mod tests;
