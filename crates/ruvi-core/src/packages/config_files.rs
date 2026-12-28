//! Options of a plugin whose text is in a file of the user (decision 0082).
//!
//! `rules = { file = "~/rules.md" }` in `[plugin.<name>.config]` stands for the
//! text of that file. The plugin and its service get the text, never the file:
//! their sandbox doesn't show it. Only `config.toml` names such a file, so
//! nothing a plugin says chooses what Ruvi reads.

use std::path::{Path, PathBuf};

use thiserror::Error;
use toml::{Table, Value};

use super::plugins::expand_tilde;
use crate::no_links;
use crate::sandbox::ProjectRoot;

/// The one key of a table that stands for a file's text.
const FILE_KEY: &str = "file";
/// Longer than any text to keep in an option.
const MAX_BYTES: u64 = 32 * 1024;

/// Why an option gets no text. Neither the plugin nor its service starts then:
/// it would work without what the user wrote, and nobody would know.
#[derive(Debug, Error)]
#[error("cannot read {}, the file of its option `{option}`: {reason}", .path.display())]
pub struct FileRefused {
    option: String,
    path: PathBuf,
    reason: String,
}

/// Puts the text in the place of each option of `config` that names a file.
/// `home` is what `~` stands for. A link in one of the `writable` folders,
/// which plugins may change, can't lead to a file.
///
/// # Errors
/// [`FileRefused`] for the first file that can't be read.
pub fn read_files(
    config: &mut Table,
    home: Option<&Path>,
    writable: &[&Path],
) -> Result<(), FileRefused> {
    for (option, value) in config {
        let Some(path) = named_file(value) else {
            continue;
        };
        let path = expand_tilde(path, home);
        match read(&path, writable) {
            Ok(text) => *value = Value::String(text),
            Err(reason) => {
                return Err(FileRefused {
                    option: option.clone(),
                    path,
                    reason,
                });
            }
        }
    }
    Ok(())
}

/// The file that `value` names. A table with anything else in it is the
/// plugin's own.
fn named_file(value: &Value) -> Option<&str> {
    let table = value.as_table().filter(|table| table.len() == 1)?;
    table.get(FILE_KEY)?.as_str()
}

fn read(path: &Path, writable: &[&Path]) -> Result<String, String> {
    if !path.is_absolute() {
        return Err("write a full path, or one with ~/".to_owned());
    }
    let way = ProjectRoot::new(path);
    if !way.way_is_known() || writable.iter().any(|dir| way.linked_in(dir)) {
        return Err("a link that a plugin can change leads to it".to_owned());
    }
    let bytes = no_links::read_plain(way.real(), MAX_BYTES)?.ok_or("there is no such file")?;
    String::from_utf8(bytes).map_err(|_| "it is not UTF-8 text".to_owned())
}

#[cfg(all(test, target_os = "linux"))]
#[path = "config_files_tests.rs"]
mod tests;
