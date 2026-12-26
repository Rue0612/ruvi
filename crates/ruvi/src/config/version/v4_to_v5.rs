//! Migrator from `config_version` 4 to 5: plugins have no `network`
//! permission any more (decision 0057), so `allow` loses it. Nothing takes its
//! place: only the user can say which `sites` a plugin reaches.

use toml_edit::{DocumentMut, Item, TableLike, Value};

const PLUGIN: &str = "plugin";
const PROJECTS: &str = "projects";
const ALLOW: &str = "allow";
const NETWORK: &str = "network";

/// Removes `"network"` from every plugin's `allow`, and from those of its
/// projects.
#[expect(
    clippy::unnecessary_wraps,
    reason = "every migrator has this signature"
)]
pub(super) fn migrate(doc: &mut DocumentMut) -> Result<(), String> {
    // Anything of another type is reported by the normal load.
    let Some(plugins) = doc.get_mut(PLUGIN).and_then(Item::as_table_like_mut) else {
        return Ok(());
    };
    for (_, plugin) in plugins.iter_mut() {
        let Some(plugin) = plugin.as_table_like_mut() else {
            continue;
        };
        remove_network(plugin);
        match plugin.get_mut(PROJECTS) {
            Some(Item::ArrayOfTables(projects)) => {
                projects.iter_mut().for_each(|table| remove_network(table));
            }
            Some(Item::Value(Value::Array(projects))) => projects
                .iter_mut()
                .filter_map(Value::as_inline_table_mut)
                .for_each(|table| remove_network(table)),
            _ => {}
        }
    }
    Ok(())
}

fn remove_network(table: &mut dyn TableLike) {
    if let Some(allow) = table.get_mut(ALLOW).and_then(Item::as_array_mut) {
        allow.retain(|name| name.as_str() != Some(NETWORK));
    }
}

#[cfg(test)]
#[path = "v4_to_v5_tests.rs"]
mod tests;
