//! Writes the theme chosen in `<leader>st` into `config.toml` (decision
//! 0153). It is the one option Ruvi sets in that file.

use std::fs;
use std::path::Path;

use toml_edit::{DocumentMut, Item, Value};

use super::version::{CURRENT_CONFIG_VERSION, replace, set_value, version_of};

/// The option's key.
const THEME_KEY: &str = "theme";

/// Sets `theme` to `name` in the file at `path` and leaves the rest of it as
/// it is. Returns whether the file changed: one that means `name` already,
/// also by leaving the default out, isn't written.
///
/// # Errors
/// Why the file stays as it was, for the user.
pub fn save_theme(path: &Path, name: &str) -> Result<bool, String> {
    let text = fs::read_to_string(path).map_err(|err| err.to_string())?;
    let Some(new) = with_theme(&text, name)? else {
        return Ok(false);
    };
    replace(path, &new).map_err(|err| err.to_string())?;
    Ok(true)
}

/// `text` with the theme `name`, or `None` when it has it already.
fn with_theme(text: &str, name: &str) -> Result<Option<String>, String> {
    let mut doc: DocumentMut = text.parse().map_err(|_| "it isn't valid TOML".to_owned())?;
    if version_of(&doc) != Ok(CURRENT_CONFIG_VERSION) {
        return Err("it has another format (:help config_version)".to_owned());
    }
    let current = doc.get(THEME_KEY).map(Item::as_str);
    if current.unwrap_or(Some(crate::theme::DEFAULT_THEME)) == Some(name) {
        return Ok(None);
    }
    if !set_value(&mut doc, THEME_KEY, Value::from(name)) {
        doc.insert(THEME_KEY, toml_edit::value(name));
    }
    Ok(Some(doc.to_string()))
}

#[cfg(test)]
#[path = "save_theme_tests.rs"]
mod tests;
