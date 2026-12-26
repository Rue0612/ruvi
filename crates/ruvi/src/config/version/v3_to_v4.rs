//! Migrator from `config_version` 3 to 4: the terminal no longer splits the
//! screen (decision 0050), so `[windows]` loses the `"split"` it could ask
//! for. A removed key falls back to the default, a new tab. `diff` stays:
//! `:diffsplit` needs both files side by side.

use toml_edit::{DocumentMut, Item};

const WINDOWS: &str = "windows";
const SPLIT_KEYS: [&str; 4] = ["open", "help", "lists", "split"];
const SPLIT: &str = "split";

/// Removes every `"split"` under `[windows]` but the one of `diff`.
#[expect(
    clippy::unnecessary_wraps,
    reason = "every migrator has this signature"
)]
pub(super) fn migrate(doc: &mut DocumentMut) -> Result<(), String> {
    // A `windows` that is not a table is reported by the normal load.
    let Some(windows) = doc.get_mut(WINDOWS).and_then(Item::as_table_like_mut) else {
        return Ok(());
    };
    for key in SPLIT_KEYS {
        if windows.get(key).and_then(Item::as_str) == Some(SPLIT) {
            windows.remove(key);
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "v3_to_v4_tests.rs"]
mod tests;
