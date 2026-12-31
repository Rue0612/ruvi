//! Name validation tests for `Manager::rollback` and `Manager::grammar_manifest`.

use super::*;

#[test]
fn rollback_and_grammar_manifest_reject_leading_hyphen_and_dot_names() {
    let tmp = tempfile::tempdir().unwrap();
    let dirs = Dirs {
        grammars: tmp.path().join("grammars"),
        servers: tmp.path().join("servers"),
        plugins: tmp.path().join("plugins"),
        lock_file: tmp.path().join("packages.lock"),
        guard: tmp.path().join("guard"),
    };
    let (grammars, servers) = (Catalog::default(), ServerCatalog::default());
    let manager =
        Manager::open_for(&dirs, &grammars, &servers, false, "testos".to_owned()).unwrap();

    for bad in ["-foo", "a.b", ".", ".."] {
        if bad != "." && bad != ".." {
            let dir = dirs.grammars.join(bad);
            std::fs::create_dir_all(&dir).unwrap();
            let manifest = GrammarManifest {
                name: bad.into(),
                file_types: vec![],
                file_names: vec![],
                symbol: None,
                inherits: vec![],
                format: PACKAGE_FORMAT,
                url: None,
                rev: None,
                queries_rev: None,
                download: std::collections::BTreeMap::new(),
            };
            std::fs::write(
                dir.join("grammar.toml"),
                toml::to_string(&manifest).unwrap(),
            )
            .unwrap();
        }
        assert!(manager.grammar_manifest(bad).is_none(), "{bad}");

        let report = manager.rollback(Kind::Grammar, &[bad.to_owned()]).unwrap();
        assert_eq!(report.changes.len(), 1, "{bad}");
        assert!(
            matches!(
                &report.changes[0].outcome,
                Outcome::Failed(PackageError::Unknown(name)) if name == bad
            ),
            "{bad}: {:?}",
            report.changes[0].outcome
        );
    }
}
