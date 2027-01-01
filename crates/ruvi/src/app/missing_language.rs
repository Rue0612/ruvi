//! Says why a file has no colors when its language isn't installed, and the
//! command that installs it (decision 0147). Ruvi installs nothing by itself.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use ruvi_core::editor::EditorState;
use ruvi_core::packages::Catalog;
use ruvi_core::treesitter::GrammarRegistry;
use ruvi_modal::{ModalEngine, Mode};

use crate::config::{RuviConfig, XdgPaths};
use crate::grammars::load_catalog;

/// What was looked at and said in this session.
#[derive(Debug, Default)]
pub(crate) struct MissingLanguage {
    /// Read for the first file without colors.
    catalog: Option<Catalog>,
    /// The file in use, and whether it was looked at.
    file: Option<PathBuf>,
    looked: bool,
    /// The message line of the last turn.
    last_message: Option<String>,
    /// The message line before the file was opened: a message stays there
    /// until something replaces it, so this one was seen.
    old_message: Option<String>,
    /// The message shown for a language.
    shown: Option<String>,
    /// Languages already told about.
    told: BTreeSet<String>,
}

impl MissingLanguage {
    /// Tells about the language of the file in use, once for each language,
    /// and takes the message away with another file. It waits while there is
    /// a message as new as the file. Returns `true` when the screen changed.
    pub(crate) fn tick(
        &mut self,
        editor: &EditorState,
        modal: &mut ModalEngine,
        config: &RuviConfig,
        paths: Option<&XdgPaths>,
    ) -> bool {
        let redraw = self.look(editor, modal, config, paths);
        if self.last_message.as_deref() != modal.status_message() {
            self.last_message = modal.status_message().map(str::to_owned);
        }
        redraw
    }

    fn look(
        &mut self,
        editor: &EditorState,
        modal: &mut ModalEngine,
        config: &RuviConfig,
        paths: Option<&XdgPaths>,
    ) -> bool {
        let mut redraw = false;
        let path = editor.active_buffer().path();
        if self.file.as_ref() != path {
            self.file = path.cloned();
            self.looked = false;
            self.old_message.clone_from(&self.last_message);
            let shown = self.shown.take();
            if shown.is_some() && modal.status_message() == shown.as_deref() {
                modal.set_status_message(None);
                redraw = true;
            }
        }
        let message = modal.status_message();
        let new = message.is_some() && message != self.old_message.as_deref();
        if self.looked || new || modal.mode() != Mode::Normal {
            return redraw;
        }
        let (Some(path), Some(installed), Some(paths)) = (path, editor.grammar_registry(), paths)
        else {
            return redraw;
        };
        self.looked = true;
        let Some(name) = self.missing(path, installed, config, paths) else {
            return redraw;
        };
        let message = format!("No colors for {name}. Install: {}", install_command(&name));
        self.told.insert(name);
        self.shown = Some(message.clone());
        modal.set_status_message(Some(message));
        true
    }

    /// The language to tell about for the file at `path`.
    fn missing(
        &mut self,
        path: &Path,
        installed: &GrammarRegistry,
        config: &RuviConfig,
        paths: &XdgPaths,
    ) -> Option<String> {
        if installed.detect(path).is_some() {
            return None;
        }
        let catalog = self
            .catalog
            .get_or_insert_with(|| load_catalog(paths, &mut std::io::sink()));
        let name = catalog.missing_for(path, installed)?;
        // Ruvi is installing these already, and says so if it can't.
        let coming = &config.treesitter.ensure_installed;
        let silent = coming.iter().any(|c| c == name) || self.told.contains(name);
        (!silent).then(|| name.to_owned())
    }
}

/// The command that installs language `name`.
pub(crate) fn install_command(name: &str) -> String {
    format!("ruvi --install-grammar {name}")
}

#[cfg(test)]
#[path = "missing_language_tests.rs"]
mod tests;
