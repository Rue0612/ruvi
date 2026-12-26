//! Migrator from `config_version` 2 to 3: `undofile` became
//! `[history.undo]`, and undo history is now off unless turned on (decision
//! 0049). A file that said `undofile = true` had turned it on.

use toml_edit::{DocumentMut, Item, Table, value};

const UNDOFILE: &str = "undofile";
const HISTORY: &str = "history";
const UNDO: &str = "undo";
const ENABLED: &str = "enabled";

/// Moves `undofile` to `[history.undo]`; a file without it is unchanged.
pub(super) fn migrate(doc: &mut DocumentMut) -> Result<(), String> {
    let Some(old) = doc.remove(UNDOFILE) else {
        return Ok(());
    };
    let on = old
        .as_bool()
        .ok_or_else(|| "`undofile` is not true or false".to_owned())?;
    if !on {
        return Ok(());
    }
    let history = doc
        .entry(HISTORY)
        .or_insert_with(|| {
            let mut table = Table::new();
            table.set_implicit(true);
            Item::Table(table)
        })
        .as_table_like_mut()
        .ok_or_else(|| "`history` is not a table".to_owned())?;
    let undo = history
        .entry(UNDO)
        .or_insert_with(|| Item::Table(Table::new()))
        .as_table_like_mut()
        .ok_or_else(|| "`history.undo` is not a table".to_owned())?;
    // What the file already says under `[history.undo]` wins.
    if !undo.contains_key(ENABLED) {
        undo.insert(ENABLED, value(true));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::config::RuviConfig;
    use crate::config::version::{Upgrade, plan};

    fn migrated(text: &str) -> RuviConfig {
        let Upgrade::Migrated { text, .. } = plan(text) else {
            panic!("not migrated: {text}");
        };
        toml::from_str(&text).unwrap()
    }

    #[test]
    fn undofile_true_stays_on_and_the_rest_stays_off() {
        let config = migrated("config_version = 2\nundofile = true\n");
        assert!(config.history.undo.enabled);
        assert!(!config.history.commands.enabled);
        assert!(
            !migrated("config_version = 2\nundofile = false\n")
                .history
                .undo
                .enabled
        );
        assert!(!migrated("config_version = 2\n").history.undo.enabled);
    }

    #[test]
    fn history_written_before_updating_wins() {
        let text = "config_version = 2\nundofile = true\n[history.undo]\nenabled = false\n";
        assert!(!migrated(text).history.undo.enabled);
    }
}
