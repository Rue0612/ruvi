//! `ruvi --install-grammar / --update-grammar / --remove-grammar / --rollback-grammar /
//! --list-grammars`.
//!
//! Grammar packages live in `$XDG_DATA_HOME/ruvi/grammars/`; the catalog is
//! Ruvi's built-in list plus `$XDG_CONFIG_HOME/ruvi/grammars.toml`.

use std::io::Write;

use ruvi_core::packages::manager::Kind;
use ruvi_core::packages::{Catalog, outdated_grammars};
use ruvi_core::treesitter::GrammarRegistry;

use crate::cli::GrammarCommand;
use crate::config::{RuviConfig, XdgPaths};
use crate::packages::{Op, run_op};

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
            code = run_op(Kind::Grammar, Op::Install, names, paths, out, err);
        }
        GrammarCommand::Update(names) => {
            code = run_op(Kind::Grammar, Op::Update, names, paths, out, err);
        }
        GrammarCommand::Remove(names) => {
            code = run_op(Kind::Grammar, Op::Remove, names, paths, out, err);
        }
        GrammarCommand::Rollback(names) => {
            code = run_op(Kind::Grammar, Op::Rollback, names, paths, out, err);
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
        assert_eq!(err, [] as [u8; 0]);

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
