//! Migrator from `config_version` 1 to 2: the plugin tables of decision 0023.
//!
//! Version 1 files may declare plugins as a `[[plugin]]` array, each entry
//! with `name = "..."`, or as `[plugins.<name>]` tables, with the host
//! settings as plain keys of `[plugins]`. Version 2 writes each plugin as
//! `[plugin.<name>]` and the host settings in `[plugin_host]`. A moved table
//! keeps its place in the file, the comments above it and everything under
//! it, so a plugin's own `config` is carried over untouched.

use toml_edit::{DocumentMut, Item, Key, Table};

/// The version 2 plugin tables, `[plugin.<name>]`; in version 1 also the
/// `[[plugin]]` array.
const PLUGIN: &str = "plugin";

/// The version 1 `[plugins]` table: plugins and host settings together.
const OLD_PLUGINS: &str = "plugins";

/// The version 2 table of host settings.
const PLUGIN_HOST: &str = "plugin_host";

/// The key that named a `[[plugin]]` entry; the table header names it now.
const NAME: &str = "name";

/// Converts the version 1 plugin forms; a file without them is unchanged.
pub(super) fn migrate(doc: &mut DocumentMut) -> Result<(), String> {
    array_to_tables(doc)?;
    split_old_plugins(doc)
}

/// `[[plugin]]` entries become `[plugin.<name>]` tables without `name`.
fn array_to_tables(doc: &mut DocumentMut) -> Result<(), String> {
    let is_array = doc
        .get(PLUGIN)
        .is_some_and(|item| item.is_array_of_tables() || item.is_array());
    if !is_array {
        return Ok(());
    }
    let Some(item) = doc.remove(PLUGIN) else {
        return Ok(());
    };
    let entries = item
        .into_array_of_tables()
        .map_err(|_| "`plugin` is a list of something other than tables".to_owned())?;
    let mut plugins = implicit_table();
    for mut entry in entries {
        let name = entry
            .remove(NAME)
            .and_then(|value| value.as_str().map(str::to_owned))
            .ok_or_else(|| "a [[plugin]] entry has no `name`".to_owned())?;
        if plugins.contains_key(&name) {
            return Err(format!("two [[plugin]] entries are named `{name}`"));
        }
        plugins.insert(&name, Item::Table(entry));
    }
    doc.insert(PLUGIN, Item::Table(plugins));
    Ok(())
}

/// `[plugins.<name>]` tables move under `[plugin]`, and the plain keys of
/// `[plugins]` move to `[plugin_host]`, which takes the place of `[plugins]`.
fn split_old_plugins(doc: &mut DocumentMut) -> Result<(), String> {
    let Some(item) = doc.remove(OLD_PLUGINS) else {
        return Ok(());
    };
    let mut old = item
        .into_table()
        .map_err(|_| "`plugins` is not a table".to_owned())?;
    let mut host = Table::new();
    host.set_position(old.position());
    *host.decor_mut() = old.decor().clone();
    let mut moved = Vec::new();
    let names: Vec<String> = old.iter().map(|(name, _)| name.to_owned()).collect();
    for name in names {
        let Some((key, value)) = old.remove_entry(&name) else {
            continue;
        };
        if value.is_table_like() {
            let table = value
                .into_table()
                .map_err(|_| format!("[plugins.{name}] is not a table"))?;
            moved.push((key, table));
        } else {
            host.insert_formatted(&key, value);
        }
    }
    insert_plugins(doc, moved)?;
    merge_host(doc, host)
}

/// Adds the moved plugin tables to `[plugin]`, refusing a name declared in
/// both forms: which one the user meant is theirs to say.
fn insert_plugins(doc: &mut DocumentMut, moved: Vec<(Key, Table)>) -> Result<(), String> {
    if moved.is_empty() {
        return Ok(());
    }
    let plugins = doc
        .entry(PLUGIN)
        .or_insert_with(|| Item::Table(implicit_table()))
        .as_table_mut()
        .ok_or_else(|| "`plugin` is not a table".to_owned())?;
    for (key, table) in moved {
        let name = key.get();
        if plugins.contains_key(name) {
            return Err(format!(
                "`{name}` is declared both as [plugins.{name}] and as [plugin.{name}]"
            ));
        }
        plugins.insert_formatted(&key, Item::Table(table));
    }
    Ok(())
}

/// Puts the host settings in `[plugin_host]`: a new table where `[plugins]`
/// was, or the end of an existing one. A setting written in both is refused.
fn merge_host(doc: &mut DocumentMut, host: Table) -> Result<(), String> {
    if host.is_empty() {
        return Ok(());
    }
    let Some(existing) = doc.get_mut(PLUGIN_HOST) else {
        doc.insert(PLUGIN_HOST, Item::Table(host));
        return Ok(());
    };
    let existing = existing
        .as_table_mut()
        .ok_or_else(|| "`plugin_host` is not a table".to_owned())?;
    for (key, value) in &host {
        if existing.contains_key(key) {
            return Err(format!(
                "`{key}` is set both in [plugins] and in [plugin_host]"
            ));
        }
        existing.insert(key, value.clone());
    }
    Ok(())
}

/// A table that has no header of its own, like `plugin` above
/// `[plugin.<name>]`.
fn implicit_table() -> Table {
    let mut table = Table::new();
    table.set_implicit(true);
    table
}

#[cfg(test)]
#[path = "v1_to_v2_tests.rs"]
mod tests;
