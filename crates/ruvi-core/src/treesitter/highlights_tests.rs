//! Which pattern colors a word, with small queries and with real code.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ropey::Rope;

use super::colors::{Colors, Paint, Source};
use super::highlights::additions_for;
use super::{GrammarRegistry, LanguageConfig, Syntax, install_package, read_manifest};
use crate::highlight::HighlightGroup;
use crate::packages::{Catalog, grammar_is_current, install_grammars_pinned};

const BUDGET: Duration = Duration::from_secs(10);

/// The words of `text` that have a color, with its name in a theme.
fn colors(config: Arc<LanguageConfig>, text: &str) -> Vec<(String, &'static str)> {
    let rope = Rope::from_str(text);
    let mut syntax = Syntax::new(config).unwrap();
    syntax.parse(&rope, BUDGET).unwrap();
    let spans = syntax.highlights(&rope, 0..rope.len_bytes(), BUDGET);
    spans
        .iter()
        .filter_map(|span| {
            let group = HighlightGroup::from_capture(syntax.capture_name(span.capture))?;
            let word = rope.byte_slice(span.start_byte..span.end_byte).to_string();
            Some((word, group.name()))
        })
        .collect()
}

/// [`colors`], with those of the languages inside `name` too.
fn all_colors(registry: &GrammarRegistry, name: &str, text: &str) -> Vec<(String, &'static str)> {
    let rope = Rope::from_str(text);
    let mut syntax = Syntax::new(registry.load(name).unwrap()).unwrap();
    syntax.parse(&rope, BUDGET).unwrap();
    let source = Source {
        registry,
        syntax: &syntax,
        rope: &rope,
    };
    let all = 0..rope.len_bytes();
    let (paint, _) = Colors::default().find(source, all, Instant::now() + BUDGET);
    let word = |(bytes, color): Paint| Some((rope.byte_slice(bytes).to_string(), color?.name()));
    paint.into_iter().filter_map(word).collect()
}

/// A folder with the JSON grammar under each `name`, with its own highlights
/// and no repository.
fn json_packages(packages: &[(&str, &str, &[&str])]) -> (tempfile::TempDir, GrammarRegistry) {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/grammars/json");
    let folder = tempfile::tempdir().unwrap();
    for (name, highlights, inherits) in packages {
        let mut manifest = read_manifest(&fixture).unwrap();
        (*name).clone_into(&mut manifest.name);
        manifest.url = None;
        manifest.symbol = Some("json".into());
        manifest.inherits = inherits.iter().map(|&parent| parent.to_owned()).collect();
        let package = install_package(folder.path(), &fixture, None, &manifest).unwrap();
        std::fs::write(package.join("queries/highlights.scm"), highlights).unwrap();
    }
    let registry = GrammarRegistry::new(Some(folder.path().to_path_buf()));
    (folder, registry)
}

/// The color of the only number in `[1]`, colored by the query `highlights`.
fn color_of_one(highlights: &str) -> Vec<(String, &'static str)> {
    let (_folder, registry) = json_packages(&[("json", highlights, &[])]);
    colors(registry.load("json").unwrap(), "[1]")
}

fn one(color: &'static str) -> Vec<(String, &'static str)> {
    vec![("1".to_owned(), color)]
}

#[test]
fn the_last_pattern_of_a_node_wins() {
    assert_eq!(
        color_of_one("(number) @variable (array (number) @function)"),
        one("function")
    );
    assert_eq!(
        color_of_one("(array (number) @function) (number) @variable"),
        one("variable")
    );
}

#[test]
fn a_priority_wins_over_the_order() {
    assert_eq!(
        color_of_one("((number) @function (#set! priority 105)) (number) @variable"),
        one("function")
    );
    assert_eq!(
        color_of_one("(number) @function ((number) @variable (#set! \"priority\" 95))"),
        one("function")
    );
}

#[test]
fn captures_that_are_not_colors_hide_none() {
    assert_eq!(color_of_one("(number) @number @spell"), one("number"));
    assert_eq!(
        color_of_one("(number) @number ((number) @_helper (#eq? @_helper \"1\"))"),
        one("number")
    );
    // `@none` is a color: the default one.
    assert_eq!(color_of_one("(number) @number (number) @none"), []);
}

#[test]
fn neovims_lua_match_is_checked() {
    let query = "(number) @number ((number) @keyword (#lua-match? @keyword \"^%-\"))";
    assert_eq!(color_of_one(query), one("number"));
}

#[test]
fn own_patterns_win_over_inherited_ones() {
    let (_folder, registry) = json_packages(&[
        ("base", "(number) @number (true) @constant", &[]),
        ("child", "(number) @function", &["base"]),
    ]);
    assert_eq!(
        colors(registry.load("child").unwrap(), "[1,true]"),
        [("1".to_owned(), "function"), ("true".into(), "constant")]
    );
}

#[test]
fn ruvis_patterns_are_only_for_the_repository_they_were_written_for() {
    let (folder, registry) = json_packages(&[("json", "(string) @string", &[])]);
    let key = |color| [("\"a\"".to_owned(), color), ("\"b\"".into(), "string")];
    let text = "{\"a\":\"b\"}";
    assert_eq!(colors(registry.load("json").unwrap(), text), key("string"));

    let manifest = folder.path().join("json/grammar.toml");
    let old = std::fs::read_to_string(&manifest).unwrap();
    let url = "url = \"https://github.com/tree-sitter/tree-sitter-json\"\n";
    std::fs::write(&manifest, format!("{url}{old}")).unwrap();
    let registry = GrammarRegistry::new(Some(folder.path().to_path_buf()));
    assert_eq!(
        colors(registry.load("json").unwrap(), text),
        key("string_special")
    );
}

#[test]
fn ruvis_patterns_that_do_not_fit_the_grammar_are_left_out() {
    let (folder, _) = json_packages(&[("json", "(number) @number", &[])]);
    let manifest = folder.path().join("json/grammar.toml");
    let old = std::fs::read_to_string(&manifest).unwrap();
    let url = "https://github.com/tree-sitter/tree-sitter-go";
    assert!(additions_for(url).is_some());
    std::fs::write(&manifest, format!("url = \"{url}\"\n{old}")).unwrap();
    let registry = GrammarRegistry::new(Some(folder.path().to_path_buf()));
    assert_eq!(colors(registry.load("json").unwrap(), "[1]"), one("number"));
}

/// A word and its color.
type Word = (&'static str, &'static str);

/// Real code of a language, with the color some of its words must have.
const CODE: [(&str, &str, &[Word]); 19] = [
    (
        "rust",
        "fn f() { let v = Some(self.size.max(n)); go(v); Kind::new(); Kind::Big(v); }",
        &[
            ("f", "function"),
            ("Some", "enum_variant"),
            ("size", "property"),
            ("max", "function"),
            ("go", "function"),
            ("Kind", "type"),
            ("new", "function"),
            ("Big", "enum_variant"),
        ],
    ),
    (
        "rust",
        "use fs::File;\nfn f() { Kind::Small; Deep::Kind::parse(u32::MAX); Row(LIMIT); io::Pair(1);\n\
         matches!(k, Kind::Wide | None); let Kind::Tall { h } = k; Kind::Flat { w: 1 }; }",
        &[
            ("File", "constructor"),
            ("Kind", "type"),
            ("Deep", "type"),
            ("Small", "enum_variant"),
            ("parse", "function"),
            ("MAX", "constant"),
            ("LIMIT", "constant"),
            ("Row", "constructor"),
            ("Pair", "constructor"),
            ("Wide", "enum_variant"),
            ("None", "enum_variant"),
            ("Tall", "enum_variant"),
            ("Flat", "enum_variant"),
        ],
    ),
    (
        "rust",
        "#[derive(Debug, serde::Serialize)]\n#[must_use]\nenum Kind {\n  #[error(\"no\")]\n  Io(#[from] Cause),\n}",
        &[
            ("derive", "attribute_derive"),
            ("Debug", "constructor"),
            ("Serialize", "constructor"),
            ("#", "attribute"),
            ("[", "punctuation"),
            ("must_use", "attribute"),
            ("error", "attribute"),
            ("from", "attribute"),
            ("\"no\"", "string"),
            ("Io", "enum_variant"),
            ("Cause", "type"),
        ],
    ),
    (
        "rust",
        "mod a { #![allow(dead_code)] }",
        &[("allow", "attribute"), ("#!", "attribute")],
    ),
    (
        "python",
        "class Foo(Bar):\n  def run(self, x: int):\n    self.size = os.join(x, len(x))\n    go(LIMIT)\n",
        &[
            ("Foo", "constructor"),
            ("run", "function"),
            ("int", "type"),
            ("size", "property"),
            ("join", "function"),
            ("len", "function_builtin"),
            ("go", "function"),
            ("LIMIT", "constant"),
        ],
    ),
    (
        "javascript",
        "class A { run(x) { this.size = x.trim(); go(LIMIT); } }",
        &[
            ("A", "constructor"),
            ("run", "function"),
            ("size", "property"),
            ("trim", "function"),
            ("go", "function"),
            ("LIMIT", "constant"),
        ],
    ),
    (
        "go",
        "package main\nfunc (p *Point) Move() { p.size = len(p.Name()); compute(p) }\n",
        &[
            ("Point", "type"),
            ("Move", "function"),
            ("p", "variable"),
            ("size", "property"),
            ("len", "function_builtin"),
            ("Name", "function"),
            ("compute", "function"),
        ],
    ),
    (
        "c",
        "int main(void) { return go(p->run(LIMIT), p->size); }",
        &[
            ("main", "function"),
            ("go", "function"),
            ("run", "function"),
            ("LIMIT", "constant"),
            ("size", "property"),
        ],
    ),
    (
        "cpp",
        "int A::run() { return this->size + v.push_back(go(LIMIT)); }",
        &[
            ("run", "function"),
            ("size", "property"),
            ("push_back", "function"),
            ("go", "function"),
            ("LIMIT", "constant"),
        ],
    ),
    (
        "css",
        "* { --gap: 4px; color: red } a:hover { margin: 0 }",
        &[
            ("*", "tag"),
            ("--gap", "variable"),
            ("color", "property"),
            ("hover", "attribute"),
        ],
    ),
    (
        "json",
        "{\"key\": \"text\"}",
        &[("\"key\"", "string_special"), ("\"text\"", "string")],
    ),
    (
        "lua",
        "local function run(x) return x:trim(), print(y.size) end",
        &[
            ("run", "function"),
            ("trim", "function"),
            ("print", "function_builtin"),
            ("size", "property"),
        ],
    ),
    (
        "yaml",
        "name: \"text\"\n",
        &[("name", "property"), ("\"text\"", "string")],
    ),
    (
        "query",
        "; text\n((a) @b (#eq? @b \"c\"))\n",
        &[("; text", "comment"), ("eq", "function")],
    ),
    (
        "markdown",
        "# A `b`\n\nGo **far** and *wide*, see [the docs](https://a.b/c) or `code`.\n",
        &[
            ("A ", "heading"),
            ("b", "raw"),
            ("far", "strong"),
            ("wide", "emphasis"),
            ("the docs", "link"),
            ("https://a.b/c", "link"),
            ("code", "raw"),
        ],
    ),
    (
        "markdown",
        "> ```rs,ignore\n> let a = \"x\n> y\";\n> ```\n\n```none\nlet\n```\n\n- a\n\n  ```json\n  [7]\n  ```\n",
        &[
            ("let", "keyword"),
            ("7", "number"),
            ("> ", "punctuation_special"),
        ],
    ),
    (
        "markdown",
        "---\nname: 5\n---\n\n| a | b |\n| - | - |\n| **far** | [x](y) |\n",
        &[
            ("name", "property"),
            ("5", "number"),
            ("far", "strong"),
            ("x", "link"),
        ],
    ),
    (
        "markdown",
        "<style>\na { color: red }\n</style>\n",
        &[("style", "tag"), ("color", "property")],
    ),
    (
        "html",
        "<p title=\"x\">a</p><script>let a = 1;</script>",
        &[("p", "tag"), ("let", "keyword"), ("1", "number")],
    ),
];

/// Needs the network and a C compiler: CI runs it in a step of its own.
/// Set `RUVI_TEST_GRAMMAR_CACHE` to reuse compiled grammars across runs.
#[test]
#[ignore = "network: fetches the catalog's grammars from GitHub"]
fn catalog_grammars_color_real_code() {
    let catalog = Catalog::builtin();
    let cache_env = std::env::var_os("RUVI_TEST_GRAMMAR_CACHE").filter(|v| !v.is_empty());
    let tempdir;
    let packages_dir: PathBuf = if let Some(dir) = cache_env {
        let dir = PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    } else {
        tempdir = tempfile::tempdir().unwrap();
        tempdir.path().to_path_buf()
    };

    let requested: Vec<&str> = CODE.iter().map(|(name, ..)| *name).collect();
    let missing: Vec<&str> = catalog
        .grammar_install_order_many(&requested)
        .unwrap()
        .into_iter()
        .map(|spec| spec.name.as_str())
        .filter(|name| !grammar_is_current(&catalog, &packages_dir, name))
        .collect();
    if !missing.is_empty() {
        install_grammars_pinned(&catalog, &packages_dir, &missing, None)
            .unwrap_or_else(|e| panic!("install {missing:?}: {e}"));
    }

    let registry = GrammarRegistry::new(Some(packages_dir));
    for (name, code, words) in CODE {
        let config = registry.load(name).unwrap();
        // Ruvi's own patterns still fit the grammar.
        if let Some(additions) = additions_for(&catalog.grammar(name).unwrap().git.url) {
            LanguageConfig::new(name, config.language().clone(), additions).unwrap();
        }
        let colors = all_colors(&registry, name, code);
        for &(word, color) in words {
            let found: Vec<_> = colors.iter().filter(|(w, _)| w == word).collect();
            assert!(!found.is_empty(), "{name}: no `{word}` in {colors:?}");
            assert!(
                found.iter().all(|(_, c)| *c == color),
                "{name}: `{word}` isn't {color}: {found:?}"
            );
        }
    }
}
