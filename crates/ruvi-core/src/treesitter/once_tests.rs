use std::path::Path;
use std::time::Duration;

use ropey::Rope;

use super::{GrammarRegistry, colors_of_text, install_package, read_manifest};
use crate::highlight::HighlightGroup;

const BUDGET: Duration = Duration::from_secs(5);

#[test]
fn colors_with_a_loaded_grammar_and_never_compiles_one() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/grammars/json");
    let packages = tempfile::tempdir().unwrap();
    let manifest = read_manifest(&fixture).unwrap();
    install_package(packages.path(), &fixture, None, &manifest).unwrap();
    let registry = GrammarRegistry::new(Some(packages.path().to_path_buf()));
    let text = Rope::from_str("{\"a\": 12}\n");
    let colors = |name: &str| colors_of_text(&registry, Path::new(name), &text, BUDGET);

    assert_eq!(colors("a.json"), []);
    assert!(!packages.path().join("json/lib").exists());

    registry.load("json").unwrap();
    let found = colors("a.json");
    let number = |span: &(usize, usize, HighlightGroup)| *span == (6, 8, HighlightGroup::Number);
    assert!(found.iter().any(number), "{found:?}");
    assert_eq!(colors("a.txt"), []);
}
