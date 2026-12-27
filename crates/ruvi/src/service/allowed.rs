//! `allowed.toml`: the plugins whose service the user said yes to, each with
//! the repository it was for.

use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::Services;
use crate::config::write_secure_file;

/// Whose turn it is to change `allowed.toml`. No plugin has a dot in its name.
const TURN: &str = "allowed.toml";
/// End of the name of the file that replaces `allowed.toml`.
const NEW_SUFFIX: &str = "toml.new";

#[derive(Debug, Default, Serialize, Deserialize)]
struct Allowed {
    /// Repository by plugin.
    #[serde(default)]
    plugins: BTreeMap<String, String>,
}

impl Allowed {
    /// What `path` says. A file that can't be read allows nothing.
    fn load(path: &Path) -> Self {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(err) => {
                if err.kind() != ErrorKind::NotFound {
                    tracing::warn!("{}: {err}", path.display());
                }
                return Self::default();
            }
        };
        toml::from_str(&text).unwrap_or_else(|err| {
            tracing::warn!("{}: {err}", path.display());
            Self::default()
        })
    }
}

impl Services {
    /// Whether the user said yes to the service of `plugin` from `url`.
    pub(super) fn is_allowed(&self, plugin: &str, url: &str) -> bool {
        let allowed = Allowed::load(&self.allowed_file());
        allowed.plugins.get(plugin).is_some_and(|from| from == url)
    }

    /// Keeps the user's yes to the service of `plugin` from `url`.
    ///
    /// # Errors
    /// Why it can't be saved.
    pub fn allow(&self, plugin: &str, url: &str) -> Result<(), String> {
        self.change(|plugins| {
            plugins.insert(plugin.to_owned(), url.to_owned());
        })
    }

    /// Forgets the user's yes to the service of `plugin`.
    pub(super) fn forget(&self, plugin: &str) -> Result<(), String> {
        if !self.allowed_file().exists() {
            return Ok(());
        }
        self.change(|plugins| {
            plugins.remove(plugin);
        })
    }

    fn change(&self, change: impl FnOnce(&mut BTreeMap<String, String>)) -> Result<(), String> {
        let _turn = self.turn(TURN)?;
        let path = self.allowed_file();
        let mut allowed = Allowed::load(&path);
        change(&mut allowed.plugins);
        let text = toml::to_string(&allowed).map_err(|err| err.to_string())?;
        // Replaced whole: a reader never sees half a list.
        let new = path.with_extension(NEW_SUFFIX);
        write_secure_file(&new, text.as_bytes())
            .and_then(|()| std::fs::rename(&new, &path))
            .map_err(|err| format!("cannot save {}: {err}", path.display()))
    }
}
