//! Options of `config.toml` about what language servers show inside the code.

use serde::{Deserialize, Serialize};

/// `inlay_hints` and `server_colors`, which are no table in the file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ServerLooksConfig {
    /// Show types and parameter names inside lines; `<leader>uh` flips one buffer (`false`).
    pub inlay_hints: bool,
    /// Color names by what the language server says they are (`true`).
    pub server_colors: bool,
}

impl Default for ServerLooksConfig {
    fn default() -> Self {
        Self {
            inlay_hints: false,
            server_colors: true,
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::config::RuviConfig;

    #[test]
    fn both_are_keys_of_the_file_itself() {
        let config: RuviConfig =
            toml::from_str("inlay_hints = true\nserver_colors = false\n").unwrap();
        assert!(config.server_looks.inlay_hints);
        assert!(!config.server_looks.server_colors);
    }
}
