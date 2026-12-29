//! Image cards in a chat (decision 0060): the plugin names a file, Ruvi
//! reads what it is, and `<CR>` or a click opens it in the user's viewer.

use std::path::{Path, PathBuf};

use ruvi_core::editor::EditorState;
use ruvi_protocols::jsonrpc::ResponseError;
use ruvi_protocols::plugin::ChatAppendParams;

use super::chat_tab::ChatTabs;
use super::host_ui::{CallScope, PluginUi};
use super::roots::{Root, lead};
use crate::features::external_term::spawn_detached;
use crate::images::config::ImagesConfig;
use crate::images::info;

/// Replaced by the image's path in the `open` command.
const PATH_PLACEHOLDER: &str = "{path}";
/// The viewer starts here, not in a folder that isn't trusted.
const START_DIR: &str = "/";
const HINT: &str = "Enter: open in your viewer";
const NOT_AN_IMAGE: &str = "Cannot show this file: it is not a PNG, JPEG, GIF or WebP image";
const OUTSIDE: &str = "Cannot show this file: it is outside the folders Ruvi shows images from";

/// An authorized image card in a chat, with its canonical path and the root
/// that authorized it so opening it can re-verify confinement.
#[derive(Debug)]
pub(super) struct ChatImage {
    pub(super) block: u64,
    pub(super) path: PathBuf,
    pub(super) root: Root,
}

/// Resolves `path` within `allowed_roots`, returning its canonical symlink-free
/// path and the authorizing root when it stays inside `allowed_roots`.
fn confined(path: &Path, allowed_roots: &[Root]) -> Option<(PathBuf, Root)> {
    if !path.is_absolute() || path.as_os_str().as_encoded_bytes().contains(&0) {
        return None;
    }
    let led = lead(path, allowed_roots)?;
    let root = allowed_roots.iter().find(|root| root.holds(&led.real))?;
    Some((led.real, root.clone()))
}

/// The card of the image at `path`, and its canonical path and authorizing root
/// when it stays inside `allowed_roots` and can be opened.
pub(super) fn card(
    path: &str,
    allowed_roots: &[Root],
    options: &ImagesConfig,
) -> (String, Option<(PathBuf, Root)>) {
    let path = Path::new(path);
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    // Said without looking at the file: the same whether it exists or not.
    let Some((real, root)) = confined(path, allowed_roots) else {
        return (format!("{name}\n{OUTSIDE}"), None);
    };
    match info::inspect_without_links(&real, options.max_bytes) {
        Some(found) => {
            let text = format!("{name} · {}\n{HINT}", found.summary());
            (text, Some((real, root)))
        }
        None => (format!("{name}\n{NOT_AN_IMAGE}"), None),
    }
}

/// Opens `path` with the user's viewer, if it still resolves inside
/// `allowed_roots` without links and is still an image. Returns why not.
pub(super) fn open(path: &Path, allowed_roots: &[Root], options: &ImagesConfig) -> Option<String> {
    // Looked at again: the file or a link on its way may have changed since the card was drawn.
    let Some((real, _)) = confined(path, allowed_roots) else {
        return Some(format!("WARN {OUTSIDE}"));
    };
    if info::inspect_without_links(&real, options.max_bytes).is_none() {
        return Some(format!("WARN {NOT_AN_IMAGE}"));
    }
    let filled = (PATH_PLACEHOLDER, &*real.to_string_lossy());
    spawn_detached(&options.open, filled, Path::new(START_DIR))
        .err()
        .map(|err| {
            let program = options.open.first().map_or("viewer", String::as_str);
            format!("WARN could not start `{program}`: {err}")
        })
}

impl PluginUi {
    /// `chat/append` with image blocks confined to `plugin`'s allowed roots and
    /// any images the user submitted to `plugin`.
    pub(super) fn append_chat(
        &mut self,
        editor: &mut EditorState,
        plugin: &str,
        params: ChatAppendParams,
        scope: &CallScope,
    ) -> Result<(), ResponseError> {
        let mut roots = self.allowed_roots(plugin, scope);
        roots.extend_from_slice(self.docked.submitted_image_roots(plugin));
        self.chats.append(editor, plugin, params, &roots)
    }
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
