//! Taking a capability that no longer exists out of `config.toml`.

use toml_edit::{DocumentMut, Item, TableLike, Value};

const PLUGIN: &str = "plugin";
const PROJECTS: &str = "projects";
const SERVICE: &str = "service";
const ALLOW: &str = "allow";

/// Removes the capability `name` from every plugin's `allow`, and from those
/// of its service and its projects.
pub(super) fn remove(doc: &mut DocumentMut, name: &str) {
    // Anything of another type is reported by the normal load.
    let Some(plugins) = doc.get_mut(PLUGIN).and_then(Item::as_table_like_mut) else {
        return;
    };
    for (_, plugin) in plugins.iter_mut() {
        let Some(plugin) = plugin.as_table_like_mut() else {
            continue;
        };
        remove_from(plugin, name);
        match plugin.get_mut(PROJECTS) {
            Some(Item::ArrayOfTables(projects)) => {
                projects
                    .iter_mut()
                    .for_each(|table| remove_from(table, name));
            }
            Some(Item::Value(Value::Array(projects))) => projects
                .iter_mut()
                .filter_map(Value::as_inline_table_mut)
                .for_each(|table| remove_from(table, name)),
            _ => {}
        }
    }
}

fn remove_from(table: &mut dyn TableLike, name: &str) {
    if let Some(allow) = table.get_mut(ALLOW).and_then(Item::as_array_mut) {
        allow.retain(|allowed| allowed.as_str() != Some(name));
    }
    if let Some(service) = table.get_mut(SERVICE).and_then(Item::as_table_like_mut) {
        remove_from(service, name);
    }
}
