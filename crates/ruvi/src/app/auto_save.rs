//! Saving files by itself (`auto_save`, decision 0157): the user's own
//! changes, once nobody types. It never asks: what needs an answer waits for
//! the user's `:w`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ruvi_core::editor::auto_save::LeftUnsaved;
use ruvi_core::git_internals::is_git_internal;
use ruvi_core::project::shown_from_cwd;
use ruvi_core::tx::BufferVersion;

use super::buffers::on_buffer_saved;
use super::recovery::unsaved_file;
use crate::*;

/// A text that was not saved, and the message that said why.
#[derive(Debug)]
struct Left {
    version: BufferVersion,
    message: String,
}

/// The files left for the user to save, so that each text is tried once and
/// each reason said once.
#[derive(Debug, Default)]
pub(crate) struct AutoSave {
    left: BTreeMap<BufferId, Left>,
}

impl AutoSave {
    /// The files with unsaved changes that were not tried yet.
    fn due(&self, editor: &EditorState) -> Vec<BufferId> {
        editor
            .buffer_ids()
            .filter(|&id| {
                unsaved_file(editor, id).is_some_and(|(_, buffer)| {
                    self.left
                        .get(&id)
                        .is_none_or(|left| left.version != buffer.version())
                })
            })
            .collect()
    }
}

/// Whether nothing is half done: no text being written, no key pending, no
/// question open and no command running.
pub(super) fn is_free(
    editor: &EditorState,
    modal: &ModalEngine,
    services: &RuntimeServices,
) -> bool {
    modal.mode() == Mode::Normal
        && !modal.waits_for_key()
        && !modal.has_pending_confirm()
        && !services.dialog.is_open()
        && editor.dialog().is_none()
        && !services.programs.is_running()
        && services.pending_save.is_none()
}

/// How long until files have to be saved; `None` when there are none.
pub(crate) fn wait(
    editor: &EditorState,
    modal: &ModalEngine,
    config: &RuviConfig,
    services: &RuntimeServices,
    now: Instant,
) -> Option<Duration> {
    let waits = config.auto_save
        && is_free(editor, modal, services)
        && !services.auto_save.due(editor).is_empty();
    let delay = Duration::from_millis(config.auto_save_delay);
    waits.then(|| services.questions.idle_in(delay, now))
}

/// Saves what is due. Returns whether the screen changed.
pub(crate) fn tick(
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    config: &RuviConfig,
    services: &mut RuntimeServices,
) -> bool {
    let here = || std::env::current_dir().and_then(|dir| dir.canonicalize());
    tick_in(here, editor, modal, config, services)
}

/// [`tick`], with the folder that Ruvi is in, asked for only when needed.
fn tick_in(
    here: impl Fn() -> std::io::Result<PathBuf>,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    config: &RuviConfig,
    services: &mut RuntimeServices,
) -> bool {
    services
        .auto_save
        .left
        .retain(|&id, _| unsaved_file(editor, id).is_some());
    if wait(editor, modal, config, services, Instant::now()) != Some(Duration::ZERO) {
        return false;
    }
    let here = here().ok();
    for id in services.auto_save.due(editor) {
        let Some(reason) = save(id, here.as_deref(), editor, services) else {
            on_buffer_saved(id, editor, services, config);
            continue;
        };
        let Some((path, buffer)) = unsaved_file(editor, id) else {
            continue;
        };
        let file = shown_from_cwd(path).display();
        let left = Left {
            version: buffer.version(),
            message: format!("WARN: {file} was not saved by itself: {reason} (:w saves it)"),
        };
        let told = services.auto_save.left.get(&id);
        if told.is_none_or(|told| told.message != left.message) {
            modal.set_status_message(Some(left.message.clone()));
        }
        services.auto_save.left.insert(id, left);
    }
    true
}

/// Saves file `id`. Returns why not, when it was left to the user.
fn save(
    id: BufferId,
    here: Option<&Path>,
    editor: &mut EditorState,
    services: &RuntimeServices,
) -> Option<String> {
    let real = editor.buffer(id)?.real_path().map(Path::to_path_buf);
    let config_file = services.xdg_paths.as_ref().map(XdgPaths::config_file);
    let refused = real.and_then(|real| refused_place(&real, here, config_file.as_deref()));
    if let Some(why) = refused {
        return Some(why.to_owned());
    }
    let left: LeftUnsaved = editor.auto_save(id).err()?;
    Some(left.to_string())
}

/// Why the file at `real` is never saved by itself, wherever its text comes
/// from.
fn refused_place(
    real: &Path,
    here: Option<&Path>,
    config_file: Option<&Path>,
) -> Option<&'static str> {
    let config_file = config_file.and_then(|path| path.canonicalize().ok());
    if config_file.is_some_and(|config| config == real) {
        return Some("a save of config.toml takes effect at once");
    }
    // A program that started Ruvi to edit a text, as `git commit` does, reads
    // a save as a yes. Those files are in `.git` or outside the folder.
    if !here.is_some_and(|here| real.starts_with(here)) {
        return Some("it is outside the current folder");
    }
    is_git_internal(real).then_some("it is one of Git's own files")
}

#[cfg(test)]
#[path = "auto_save_tests.rs"]
mod tests;
