//! Non-destructive validation of `config.toml` keys and semantic string values.
//!
//! Unknown keys in `RuviConfig` and its nested tables are reported without
//! discarding valid sibling settings. Plugin-owned `[plugin.<name>.config]`
//! tables and user-defined `[keymaps]` context subtables are skipped.

use std::sync::OnceLock;

use ruvi_core::placement::{WindowOpen, WindowPlacement};

use super::RuviConfig;
use super::report::FILE_LABEL;

/// Top-level tables whose subkeys are user-defined or plugin-owned.
const FREEFORM_TABLES: &[&str] = &["keymaps", "plugin"];

/// Returns the reference TOML table containing every known Ruvi config key
/// across `RuviConfig` and all nested Ruvi tables.
fn schema_table() -> &'static toml::Table {
    static SCHEMA: OnceLock<toml::Table> = OnceLock::new();
    SCHEMA.get_or_init(|| {
        let prototype = RuviConfig {
            windows: WindowPlacement {
                open: WindowOpen::Tab,
                help: Some(WindowOpen::Tab),
                lists: Some(WindowOpen::Tab),
                split: Some(WindowOpen::Tab),
                diff: Some(WindowOpen::Split),
            },
            transparent_background: Some(true),
            ..RuviConfig::default()
        };
        toml::Table::try_from(prototype)
            .expect("RuviConfig schema prototype must serialize to a TOML table")
    })
}

/// Validates raw TOML text and the parsed `cfg`, appending one-line warnings
/// to `out`.
pub(super) fn validate_raw(raw: &str, cfg: &RuviConfig, out: &mut Vec<String>) {
    if let Ok(table) = raw.parse::<toml::Table>() {
        validate_table_and_config(&table, cfg, out);
    } else {
        collect_semantic_warnings(cfg, out);
    }
}

/// Validates parsed `table` for unknown keys and `cfg` for invalid semantic
/// string values, appending one-line warnings to `out`.
pub(super) fn validate_table_and_config(
    table: &toml::Table,
    cfg: &RuviConfig,
    out: &mut Vec<String>,
) {
    collect_unknown_keys(table, schema_table(), "", out);
    collect_semantic_warnings(cfg, out);
}

/// Recursively compares `user` against `schema`, recording any unknown key as
/// a single-line warning while skipping freeform top-level tables.
fn collect_unknown_keys(
    user: &toml::Table,
    schema: &toml::Table,
    prefix: &str,
    out: &mut Vec<String>,
) {
    for (key, value) in user {
        if prefix.is_empty() && FREEFORM_TABLES.contains(&key.as_str()) {
            continue;
        }
        let path = if prefix.is_empty() {
            key.clone()
        } else {
            format!("{prefix}.{key}")
        };
        match schema.get(key) {
            None => {
                out.push(format!("{FILE_LABEL}: unknown key `{path}` (ignored)"));
            }
            Some(toml::Value::Table(sub_schema)) => {
                if let toml::Value::Table(sub_user) = value {
                    collect_unknown_keys(sub_user, sub_schema, &path, out);
                }
            }
            Some(_) => {}
        }
    }
}

/// Validates semantic string options (`leader`, `localleader`, `signcolumn`,
/// `inccommand`) and records concise fallback warnings.
pub(super) fn collect_semantic_warnings(cfg: &RuviConfig, out: &mut Vec<String>) {
    validate_leader("leader", &cfg.leader, out);
    validate_leader("localleader", &cfg.localleader, out);
    if !cfg.signcolumn.eq_ignore_ascii_case("yes") && !cfg.signcolumn.eq_ignore_ascii_case("no") {
        out.push(format!(
            "{FILE_LABEL}: invalid `signcolumn` {:?} (expected \"yes\" or \"no\"); using \"yes\"",
            cfg.signcolumn
        ));
    }
    if !cfg.inccommand.eq_ignore_ascii_case("split")
        && !cfg.inccommand.eq_ignore_ascii_case("nosplit")
        && !cfg.inccommand.is_empty()
    {
        out.push(format!(
            "{FILE_LABEL}: invalid `inccommand` {:?} (expected \"split\" or \"nosplit\"); using \"split\"",
            cfg.inccommand
        ));
    }
}

fn validate_leader(name: &str, value: &str, out: &mut Vec<String>) {
    let valid = ruvi_modal::KeySequence::parse(value)
        .map(|seq| seq.0)
        .is_ok_and(|keys| keys.len() == 1);
    if !valid {
        out.push(format!(
            "{FILE_LABEL}: invalid `{name}` {value:?} (must be one key); using Space"
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shipped_config_produces_no_warnings() {
        let raw = super::super::shipped::SHIPPED_CONFIG;
        let cfg: RuviConfig = toml::from_str(raw).unwrap();
        let mut warnings = Vec::new();
        validate_raw(raw, &cfg, &mut warnings);
        assert_eq!(warnings, Vec::<String>::new());
    }

    #[test]
    fn every_nested_ruvi_table_reports_unknown_keys() {
        let raw = "
config_version = 3
[listchars]
bogus = 1
[treesitter]
bogus = 1
[servers]
bogus = 1
[packages]
bogus = 1
[statusline]
bogus = 1
[statuscolumn]
bogus = 1
[cmdline_completion]
bogus = 1
[lsp_progress]
bogus = 1
[format]
bogus = 1
[completion]
bogus = 1
[textobjects]
bogus = 1
[surround]
bogus = 1
[indent_guides]
bogus = 1
[todo_comments]
bogus = 1
[git_signs]
bogus = 1
[git_signs.chars]
bogus = 1
[windows]
bogus = 1
";
        let cfg: RuviConfig = toml::from_str(raw).unwrap();
        let mut warnings = Vec::new();
        validate_raw(raw, &cfg, &mut warnings);
        for expected in [
            "listchars.bogus",
            "treesitter.bogus",
            "servers.bogus",
            "packages.bogus",
            "statusline.bogus",
            "statuscolumn.bogus",
            "cmdline_completion.bogus",
            "lsp_progress.bogus",
            "format.bogus",
            "completion.bogus",
            "textobjects.bogus",
            "surround.bogus",
            "indent_guides.bogus",
            "todo_comments.bogus",
            "git_signs.bogus",
            "git_signs.chars.bogus",
            "windows.bogus",
        ] {
            assert!(
                warnings.iter().any(|w| w.contains(expected)),
                "missing warning for {expected}: {warnings:?}"
            );
        }
    }
}
