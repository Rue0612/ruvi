//! Where Ruvi keeps its files: the XDG directories and what is in them.

use std::path::PathBuf;

use etcetera::{BaseStrategy, choose_base_strategy};

use super::ConfigError;

/// Resolved XDG directories used by Ruvi.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XdgPaths {
    /// `~/.config/ruvi`
    pub config_dir: PathBuf,
    /// `~/.local/share/ruvi`
    pub data_dir: PathBuf,
    /// `~/.local/state/ruvi`
    pub state_dir: PathBuf,
}

impl XdgPaths {
    /// Resolves XDG directories for Ruvi via [`etcetera::choose_base_strategy`].
    pub fn resolve() -> Result<Self, ConfigError> {
        let strategy = choose_base_strategy().map_err(|e| ConfigError::Xdg(e.to_string()))?;
        let config_dir = strategy.config_dir().join("ruvi");
        let data_dir = strategy.data_dir().join("ruvi");
        let state_dir = strategy
            .state_dir()
            .unwrap_or_else(|| strategy.data_dir())
            .join("ruvi");
        Ok(Self {
            config_dir,
            data_dir,
            state_dir,
        })
    }

    /// Constructs [`XdgPaths`] from explicit root directories (useful for tests).
    #[must_use]
    pub const fn from_dirs(config_dir: PathBuf, data_dir: PathBuf, state_dir: PathBuf) -> Self {
        Self {
            config_dir,
            data_dir,
            state_dir,
        }
    }

    /// Path to `~/.config/ruvi/config.toml`.
    #[must_use]
    pub fn config_file(&self) -> PathBuf {
        self.config_dir.join("config.toml")
    }

    /// Path to `~/.config/ruvi/themes`.
    #[must_use]
    pub fn themes_dir(&self) -> PathBuf {
        self.config_dir.join("themes")
    }

    /// Path to `~/.local/share/ruvi/trusted_roots.toml`.
    #[must_use]
    pub fn trusted_roots_file(&self) -> PathBuf {
        self.data_dir.join("trusted_roots.toml")
    }

    /// Path to `~/.local/share/ruvi/grammars` (installed Tree-sitter grammar packages).
    #[must_use]
    pub fn grammars_dir(&self) -> PathBuf {
        self.data_dir.join("grammars")
    }

    /// Path to `~/.config/ruvi/grammars.toml` (user additions to the grammar catalog).
    #[must_use]
    pub fn grammar_catalog_file(&self) -> PathBuf {
        self.config_dir.join("grammars.toml")
    }

    /// Path to `~/.local/share/ruvi/servers` (language servers installed by Ruvi).
    #[must_use]
    pub fn servers_dir(&self) -> PathBuf {
        self.data_dir.join("servers")
    }

    /// Path to `~/.local/share/ruvi/plugins` (external plugins fetched by Ruvi).
    #[must_use]
    pub fn plugins_dir(&self) -> PathBuf {
        self.data_dir.join("plugins")
    }

    /// Directory an external plugin owns for its own state
    /// (`~/.local/share/ruvi/plugin-data/<name>`). It is separate from the
    /// plugin's source, so updating or reinstalling the plugin keeps it.
    #[must_use]
    pub fn plugin_data_dir(&self, name: &str) -> PathBuf {
        self.plugin_data_root().join(name)
    }

    /// Directory with every plugin's own directory. Plugins write here
    /// freely, so nothing in it runs outside the sandbox.
    #[must_use]
    pub fn plugin_data_root(&self) -> PathBuf {
        self.data_dir.join("plugin-data")
    }

    /// Path to `~/.config/ruvi/packages.lock` (exact versions of installed packages).
    #[must_use]
    pub fn lock_file(&self) -> PathBuf {
        self.config_dir.join("packages.lock")
    }

    /// Path of the file locked while packages are being changed.
    #[must_use]
    pub fn packages_guard_file(&self) -> PathBuf {
        self.data_dir.join(".packages.guard")
    }

    /// Path to `~/.config/ruvi/servers.toml` (user additions to the server catalog).
    #[must_use]
    pub fn server_catalog_file(&self) -> PathBuf {
        self.config_dir.join("servers.toml")
    }

    /// The key of the branches Ruvi made (decision 0086).
    #[must_use]
    pub fn pull_request_key(&self) -> PathBuf {
        self.state_dir.join("pull-request.key")
    }

    /// Path to `~/.local/state/ruvi/ruvi.log`.
    #[must_use]
    pub fn log_file(&self) -> PathBuf {
        self.state_dir.join("ruvi.log")
    }
}
