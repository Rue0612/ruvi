use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use ruvi_protocols::lsp::ServerKey;
use ruvi_protocols::lsp::sync::LspStatus;
use ruvi_protocols::plugin_host::{PluginState, PluginStatus};

use super::checks::{LanguageFacts, RuviFacts};
use super::*;

/// A system where everything works.
fn healthy() -> Facts {
    Facts {
        ruvi: RuviFacts {
            config: Some("~/.config/ruvi/config.toml".to_owned()),
            config_problem: None,
            true_color: true,
            desktop: true,
        },
        missing: BTreeSet::new(),
        languages: LanguageFacts {
            grammars: vec!["lua".to_owned(), "rust".to_owned()],
            servers: vec![
                server("rust_analyzer", "rust", "in $PATH"),
                server("taplo", "toml", "installed by Ruvi"),
            ],
            missing: Vec::new(),
            status: Some(LspStatus {
                running: vec![(key("rust_analyzer"), 1)],
                ..LspStatus::default()
            }),
        },
        plugins: BTreeMap::new(),
        bubblewrap: true,
    }
}

fn server(name: &str, language: &str, place: &'static str) -> (String, Vec<String>, &'static str) {
    (name.to_owned(), vec![language.to_owned()], place)
}

fn key(name: &str) -> ServerKey {
    ServerKey {
        name: name.to_owned(),
        root: PathBuf::from("/proj"),
    }
}

fn text(facts: &Facts) -> String {
    page(&check(facts)).0
}

fn plugin(state: PluginState, error: Option<&str>) -> PluginStatus {
    PluginStatus {
        state,
        crashes: 0,
        last_error: error.map(str::to_owned),
        subscribed: BTreeSet::new(),
    }
}

#[test]
fn when_all_works_it_says_so_with_a_line_for_each_part() {
    let version = env!("CARGO_PKG_VERSION");
    let expected = format!(
        "No problems found

All good
✓ Ruvi        version, settings, colors, clipboard
  version     {version}
  settings    ~/.config/ruvi/config.toml
  colors      24-bit
  clipboard   of the desktop
✓ Programs    git, curl, tar, gzip, unzip, cc
  git         Git signs, blame and comparisons
  curl        downloads
  tar         unpacks downloads
  gzip        unpacks downloads
  unzip       unpacks downloads
  cc          compiles the grammars
✓ Languages   lua, rust, toml
  lua         grammar
  rust        grammar, rust_analyzer running
  toml        taplo installed by Ruvi
"
    );
    assert_eq!(text(&healthy()), expected);
}

#[test]
fn problems_come_first_the_errors_before_the_warnings() {
    let mut facts = healthy();
    facts.missing = BTreeSet::from(["unzip"]);
    let status = facts.languages.status.as_mut().unwrap();
    status.failed = vec![(key("taplo"), "exit status 101\n  at start".to_owned())];
    let text = text(&facts);
    let expected = "1 error, 1 warning

✗ taplo stopped: exit status 101 at start
  No completion or errors in toml files.
  Start it again: :lsprestart taplo

▲ unzip not found
  Some language servers come in a .zip and can't be installed.
  Install it with your system's package manager: unzip

All good
";
    assert!(text.starts_with(expected), "{text}");
    let good = &text[expected.len()..];
    assert!(!good.contains("unzip") && !good.contains("taplo"), "{good}");
}

#[test]
fn a_plugin_that_stopped_says_why_and_how_to_start_it() {
    let mut facts = healthy();
    facts.bubblewrap = false;
    assert!(
        text(&facts).starts_with("No problems"),
        "no plugin needs it"
    );
    facts.plugins = BTreeMap::from([
        ("demo".to_owned(), plugin(PluginState::Quarantined, None)),
        ("other".to_owned(), plugin(PluginState::Running, None)),
    ]);
    let text = text(&facts);
    assert!(text.contains("✗ demo stopped: it crashed\n"), "{text}");
    assert!(text.contains(": :pluginrestart demo\n"), "{text}");
    assert!(text.contains("▲ bubblewrap not found\n"), "{text}");
    assert!(text.contains("✓ Plugins     other\n"), "{text}");
}

#[test]
fn a_config_that_cannot_be_read_is_an_error() {
    let mut facts = healthy();
    facts.ruvi.config_problem = Some("config.toml: line 3: expected `=`".to_owned());
    let text = text(&facts);
    let title = "1 error\n\n✗ config.toml: line 3: expected `=`\n";
    assert!(text.starts_with(title), "{text}");
}

#[test]
fn servers_that_are_missing_untrusted_or_off_are_told_apart() {
    let mut facts = healthy();
    facts.languages.missing = vec!["lua_ls".to_owned()];
    let status = facts.languages.status.as_mut().unwrap();
    status.untrusted = vec![key("clangd")];
    let shown = text(&facts);
    assert!(shown.starts_with("2 warnings\n"), "{shown}");
    assert!(shown.contains("▲ clangd waits for your trust\n"), "{shown}");
    assert!(
        shown.contains(": ruvi --install-server lua_ls\n"),
        "{shown}"
    );
    facts.languages.status = None;
    let shown = text(&facts);
    assert!(shown.contains("taplo off (lsp = false)\n"), "{shown}");
}

#[test]
fn a_long_part_counts_the_names_that_do_not_fit() {
    let mut facts = healthy();
    facts.languages.grammars = ('a'..='h').map(String::from).collect();
    facts.languages.servers.clear();
    let text = text(&facts);
    assert!(text.contains("a, b, c, d, e, f and 2 more\n"), "{text}");
}

#[test]
fn each_part_is_a_fold_and_the_marks_have_their_colors() {
    let mut facts = healthy();
    facts.missing = BTreeSet::from(["unzip"]);
    let (text, look) = page(&check(&facts));
    let rows: Vec<_> = text.lines().collect();
    let first: Vec<_> = look.folds.iter().map(|&(first, _)| rows[first]).collect();
    assert_eq!(first.len(), 3);
    assert!(first.iter().all(|row| row.starts_with(GOOD_MARK)));
    assert_eq!(look.folds[2].1, rows.len() - 1);
    let spans = &look.highlights[&BufferRow(2)];
    let mark = (0, WARNING_MARK.len(), HighlightGroup::Type);
    assert_eq!(spans[..], [mark]);
    let fix = look.highlights[&BufferRow(4)].last().unwrap();
    assert_eq!(&rows[4][fix.0..fix.1], "unzip");
    assert_eq!(fix.2, HighlightGroup::Raw);
}
