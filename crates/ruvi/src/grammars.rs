//! `ruvi --install-grammar / --update-grammar / --remove-grammar / --list-grammars`.
//!
//! Grammar packages live in `$XDG_DATA_HOME/ruvi/grammars/`; the catalog is
//! Ruvi's built-in list plus `$XDG_CONFIG_HOME/ruvi/grammars.toml`.

use std::io::Write;

use ruvi_core::packages::{Catalog, install_grammar, outdated_grammars, update_grammars};
use ruvi_core::treesitter::{GrammarRegistry, remove_package};

use crate::cli::GrammarCommand;
use crate::config::{RuviConfig, XdgPaths};

/// Loads the built-in catalog merged with the user's `grammars.toml`, if any.
///
/// A broken user catalog is reported on `err` and otherwise ignored.
pub fn load_catalog(paths: &XdgPaths, err: &mut dyn Write) -> Catalog {
    let mut catalog = Catalog::builtin();
    let user_file = paths.grammar_catalog_file();
    if let Ok(text) = std::fs::read_to_string(&user_file) {
        match Catalog::from_toml(&text) {
            Ok(user) => catalog.merge(user),
            Err(e) => {
                let _ = writeln!(err, "ruvi: ignoring {}: {e}", user_file.display());
            }
        }
    }
    catalog
}

/// Runs a grammar command, writing progress to `out` and problems to `err`.
/// Returns the process exit code.
pub fn run(
    command: &GrammarCommand,
    paths: &XdgPaths,
    config: &RuviConfig,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    let packages_dir = paths.grammars_dir();
    let mut code = 0;
    match command {
        GrammarCommand::Install(names) => {
            let catalog = load_catalog(paths, err);
            for name in names {
                let _ = writeln!(out, "Installing {name}...");
                match install_grammar(&catalog, &packages_dir, name) {
                    Ok(installed) => {
                        let _ = writeln!(out, "Installed: {}", installed.join(", "));
                    }
                    Err(e) => {
                        let _ = writeln!(err, "ruvi: {e}");
                        code = 1;
                    }
                }
            }
        }
        GrammarCommand::Update(names) => {
            let catalog = load_catalog(paths, err);
            let _ = writeln!(out, "Updating {}...", names.join(", "));
            match update_grammars(&catalog, &packages_dir, names) {
                Ok(updated) if updated.is_empty() => {
                    let _ = writeln!(out, "Nothing to update");
                }
                Ok(updated) => {
                    let _ = writeln!(out, "Updated: {}", updated.join(", "));
                }
                Err(e) => {
                    let _ = writeln!(err, "ruvi: {e}");
                    code = 1;
                }
            }
        }
        GrammarCommand::Remove(names) => {
            for name in names {
                match remove_package(&packages_dir, name) {
                    Ok(true) => {
                        let _ = writeln!(out, "Removed {name}");
                    }
                    Ok(false) => {
                        let _ = writeln!(err, "ruvi: grammar `{name}` is not installed");
                        code = 1;
                    }
                    Err(e) => {
                        let _ = writeln!(err, "ruvi: {e}");
                        code = 1;
                    }
                }
            }
        }
        GrammarCommand::List => {
            let catalog = load_catalog(paths, err);
            let registry = GrammarRegistry::new(Some(packages_dir.clone()));
            let installed = registry.available();
            let disabled = &config.treesitter.disabled;
            let _ = writeln!(out, "Installed grammars ({}):", packages_dir.display());
            if installed.is_empty() {
                let _ = writeln!(out, "  (none)");
            }
            let outdated = outdated_grammars(&catalog, &packages_dir);
            for name in &installed {
                let note = if disabled.contains(name) {
                    " (disabled)"
                } else if outdated.contains(name) {
                    " (outdated: run `ruvi --update-grammar all`)"
                } else {
                    ""
                };
                let _ = writeln!(out, "  {name}{note}");
            }
            let _ = writeln!(out, "Available to install:");
            for name in catalog.grammar_names() {
                if !installed.iter().any(|i| i == name) {
                    let _ = writeln!(out, "  {name}");
                }
            }
        }
    }
    code
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(root: &std::path::Path) -> XdgPaths {
        XdgPaths::from_dirs(root.join("config"), root.join("data"), root.join("state"))
    }

    #[test]
    fn list_shows_catalog_and_installed_grammars() {
        let tmp = tempfile::tempdir().unwrap();
        let mut out = Vec::new();
        let mut err = Vec::new();
        let code = run(
            &GrammarCommand::List,
            &paths(tmp.path()),
            &RuviConfig::default(),
            &mut out,
            &mut err,
        );
        assert_eq!(code, 0);
        let out = String::from_utf8(out).unwrap();
        assert!(out.contains("(none)"), "{out}");
        assert!(out.contains("  rust\n"), "{out}");
    }

    #[test]
    fn user_catalog_is_merged_and_bad_ones_reported() {
        let tmp = tempfile::tempdir().unwrap();
        let p = paths(tmp.path());
        std::fs::create_dir_all(&p.config_dir).unwrap();
        std::fs::write(
            p.grammar_catalog_file(),
            "[[grammar]]\nname = \"mylang\"\nurl = \"https://example.invalid/x\"\nrev = \"0123456789012345678901234567890123456789\"\n",
        )
        .unwrap();
        let mut err = Vec::new();
        assert!(load_catalog(&p, &mut err).grammar("mylang").is_some());
        assert!(err.is_empty());

        std::fs::write(p.grammar_catalog_file(), "not toml [").unwrap();
        let catalog = load_catalog(&p, &mut err);
        assert!(catalog.grammar("rust").is_some());
        assert!(String::from_utf8(err).unwrap().contains("ignoring"));
    }

    #[test]
    fn updating_a_missing_grammar_fails_cleanly() {
        let tmp = tempfile::tempdir().unwrap();
        let mut out = Vec::new();
        let mut err = Vec::new();
        let code = run(
            &GrammarCommand::Update(vec!["lua".into()]),
            &paths(tmp.path()),
            &RuviConfig::default(),
            &mut out,
            &mut err,
        );
        assert_eq!(code, 1);
        assert!(String::from_utf8(err).unwrap().contains("not installed"));

        let mut out = Vec::new();
        let code = run(
            &GrammarCommand::Update(vec!["all".into()]),
            &paths(tmp.path()),
            &RuviConfig::default(),
            &mut out,
            &mut Vec::new(),
        );
        assert_eq!(code, 0);
        assert!(
            String::from_utf8(out)
                .unwrap()
                .contains("Nothing to update")
        );
    }

    #[test]
    fn removing_a_missing_grammar_fails_cleanly() {
        let tmp = tempfile::tempdir().unwrap();
        let mut out = Vec::new();
        let mut err = Vec::new();
        let code = run(
            &GrammarCommand::Remove(vec!["lua".into()]),
            &paths(tmp.path()),
            &RuviConfig::default(),
            &mut out,
            &mut err,
        );
        assert_eq!(code, 1);
        assert!(String::from_utf8(err).unwrap().contains("not installed"));
    }
}
