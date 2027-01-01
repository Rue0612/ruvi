use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use ruvi_core::packages::debuggers;
use ruvi_core::sandbox::Unsandboxed;
use ruvi_protocols::lsp::ServerKey;
use ruvi_protocols::lsp::sync::LspStatus;
use ruvi_protocols::plugin_host::{PluginState, PluginStatus};

use super::checks::{DebuggerState, LanguageFacts, RuviFacts};
use super::*;
use crate::config::XdgPaths;
use crate::debuggers::debuggers_dir;

/// A system where everything works.
fn healthy() -> Facts {
    Facts {
        platform: None,
        ruvi: RuviFacts {
            config: Some("~/.config/ruvi/config.toml".to_owned()),
            config_problem: None,
            true_color: true,
            desktop: true,
        },
        missing: BTreeSet::new(),
        codelldb: DebuggerState::Installed("1.12.3".to_owned()),
        languages: LanguageFacts {
            grammars: vec!["lua".to_owned(), "rust".to_owned()],
            servers: vec![
                server("rust_analyzer", "rust", "in $PATH"),
                server("taplo", "toml", "installed by Ruvi"),
            ],
            without_grammar: BTreeSet::new(),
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
✓ Programs    git, curl, tar, gzip, unzip, cc and 2 more
  git         Git signs, blame and comparisons
  curl        downloads
  tar         unpacks downloads
  gzip        unpacks downloads
  unzip       unpacks downloads
  cc          compiles the grammars
  gpgv        verifies signed plugin programs
  codelldb    debugging (1.12.3)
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
fn the_language_of_an_open_file_that_is_not_installed_is_a_warning() {
    let mut facts = healthy();
    facts.languages.without_grammar = BTreeSet::from(["markdown".to_owned()]);
    let expected = "1 warning

▲ markdown not installed
  No colors or folds in markdown files.
  Install it in a terminal, then open Ruvi again: ruvi --install-grammar markdown
";
    let text = text(&facts);
    assert!(text.starts_with(expected), "{text}");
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

#[test]
fn macos_and_windows_do_not_warn_about_desktop_or_bubblewrap() {
    for (platform, sandbox_line) in [
        (
            Unsandboxed::Other,
            "  sandbox     none on this system yet\n",
        ),
        (
            Unsandboxed::Windows,
            "  sandbox     none on Windows (run under WSL for the Linux sandbox)\n",
        ),
    ] {
        let mut facts = healthy();
        facts.platform = Some(platform);
        facts.ruvi.desktop = false;
        facts.bubblewrap = false;
        facts.plugins = BTreeMap::from([("demo".to_owned(), plugin(PluginState::Running, None))]);

        let shown = text(&facts);
        assert!(shown.starts_with("No problems found\n"), "{shown}");
        assert!(!shown.contains("No desktop found"), "{shown}");
        assert!(!shown.contains("bubblewrap not found"), "{shown}");
        assert!(shown.contains("  clipboard   of the desktop\n"), "{shown}");
        assert!(shown.contains(sandbox_line), "{shown}");
    }
}

#[test]
fn linux_warns_when_desktop_or_bubblewrap_is_missing() {
    let mut facts = healthy();
    facts.platform = None;
    facts.ruvi.desktop = false;
    facts.bubblewrap = false;
    facts.plugins = BTreeMap::from([("demo".to_owned(), plugin(PluginState::Running, None))]);

    let shown = text(&facts);
    assert!(shown.starts_with("2 warnings\n"), "{shown}");
    assert!(shown.contains("▲ No desktop found\n"), "{shown}");
    assert!(
        shown.contains("Set by the desktop: WAYLAND_DISPLAY or DISPLAY\n"),
        "{shown}"
    );
    assert!(shown.contains("▲ bubblewrap not found\n"), "{shown}");
    assert!(
        shown.contains("Install it with your system's package manager: bubblewrap\n"),
        "{shown}"
    );
}

#[test]
fn missing_gpgv_warns_under_programs() {
    let mut facts = healthy();
    facts.missing = BTreeSet::from(["gpgv"]);

    let shown = text(&facts);
    assert!(shown.starts_with("1 warning\n"), "{shown}");
    assert!(shown.contains("▲ gpgv not found\n"), "{shown}");
    assert!(
        shown.contains("Install it with your system's package manager: gpgv\n"),
        "{shown}"
    );
    let good = shown.split("All good\n").nth(1).unwrap();
    assert!(!good.contains("gpgv"), "{good}");
}

#[test]
fn codelldb_reports_installed_outdated_and_missing_states() {
    let mut facts = healthy();
    facts.codelldb = DebuggerState::Missing;
    let shown = text(&facts);
    assert!(shown.starts_with("1 warning\n"), "{shown}");
    assert!(shown.contains("▲ codelldb not installed\n"), "{shown}");
    assert!(
        shown.contains("Install it in a terminal: ruvi --install-debugger codelldb\n"),
        "{shown}"
    );

    facts.codelldb = DebuggerState::Outdated {
        installed: "1.10.0".to_owned(),
        expected: "1.12.3".to_owned(),
    };
    let shown = text(&facts);
    assert!(shown.starts_with("1 warning\n"), "{shown}");
    assert!(
        shown.contains("▲ codelldb 1.10.0 is installed, this Ruvi uses 1.12.3\n"),
        "{shown}"
    );
    assert!(
        shown.contains("Update it in a terminal: ruvi --install-debugger codelldb\n"),
        "{shown}"
    );

    facts.codelldb = DebuggerState::Installed("1.12.3".to_owned());
    let shown = text(&facts);
    assert!(shown.starts_with("No problems found\n"), "{shown}");
    assert!(
        shown.contains("  codelldb    debugging (1.12.3)\n"),
        "{shown}"
    );
}

#[test]
fn gather_codelldb_reads_manifest_and_executable_from_disk() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = XdgPaths::from_dirs(
        tmp.path().join("config"),
        tmp.path().join("data"),
        tmp.path().join("state"),
    );
    let pinned = debuggers::catalog()
        .into_iter()
        .find(|spec| spec.name == "codelldb")
        .unwrap()
        .version;

    assert_eq!(DebuggerState::gather(None), DebuggerState::Missing);
    assert_eq!(DebuggerState::gather(Some(&paths)), DebuggerState::Missing);

    let dir = debuggers_dir(&paths).join("codelldb");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("adapter"), "").unwrap();
    std::fs::write(
        dir.join("debugger.toml"),
        "version = \"0.1\"\nbin = \"adapter\"\n",
    )
    .unwrap();
    assert_eq!(
        DebuggerState::gather(Some(&paths)),
        DebuggerState::Outdated {
            installed: "0.1".to_owned(),
            expected: pinned.clone(),
        }
    );

    std::fs::write(
        dir.join("debugger.toml"),
        format!("version = \"{pinned}\"\nbin = \"adapter\"\n"),
    )
    .unwrap();
    assert_eq!(
        DebuggerState::gather(Some(&paths)),
        DebuggerState::Installed(pinned)
    );

    std::fs::remove_file(dir.join("adapter")).unwrap();
    assert_eq!(DebuggerState::gather(Some(&paths)), DebuggerState::Missing);
}
