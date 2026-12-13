//! Rule (Rue, 2026-12-13): no giant source files.
//!
//! A `.rs` file stays at or under [`MAX_FILE_LINES`] lines so it can be read
//! and reviewed by hand. Tests kept in their own file count on their own.
//! Functions have their own limit, enforced by `clippy::too_many_lines` (see
//! `clippy.toml`). See AGENTS.md rule 9.
//!
//! Files that were already over the limit when the rule was added are listed in
//! [`LEGACY_FILES`] with their size at that time. The list can only shrink: a
//! listed file may not grow past its recorded size, and an entry must be
//! removed once its file is split under the limit.

use std::fs;
use std::path::{Path, PathBuf};

/// Largest allowed size of a `.rs` file, in lines.
const MAX_FILE_LINES: usize = 500;

/// Files over the limit when the rule was added, with their line count then.
/// Split them in follow-up PRs and delete their entries; never add one.
const LEGACY_FILES: &[(&str, usize)] = &[
    ("ruvi-core/src/buffer.rs", 1395),
    ("ruvi-core/src/diagnostics.rs", 589),
    ("ruvi-core/src/display_map.rs", 1012),
    ("ruvi-core/src/editor/mod.rs", 1542),
    ("ruvi-core/src/indent_guides.rs", 1361),
    ("ruvi-core/src/io.rs", 553),
    ("ruvi-core/src/layout.rs", 728),
    ("ruvi-core/src/packages/manager.rs", 811),
    ("ruvi-core/src/packages/manager_tests.rs", 536),
    ("ruvi-core/src/packages/mod.rs", 666),
    ("ruvi-core/src/packages/servers.rs", 753),
    ("ruvi-core/src/packages/status.rs", 541),
    ("ruvi-core/src/sandbox.rs", 654),
    ("ruvi-core/src/syntax_map.rs", 589),
    ("ruvi-core/src/treesitter/language.rs", 503),
    ("ruvi-core/src/treesitter/tests.rs", 742),
    ("ruvi-core/src/tx.rs", 836),
    ("ruvi-core/src/watcher.rs", 559),
    ("ruvi-core/tests/wave2a_contracts.rs", 607),
    ("ruvi-core/tests/wave2b_persistence.rs", 585),
    ("ruvi-core/tests/wave2b_watcher_project.rs", 533),
    ("ruvi-modal/src/actions.rs", 975),
    ("ruvi-modal/src/ai.rs", 811),
    ("ruvi-modal/src/autopairs.rs", 711),
    ("ruvi-modal/src/dispatch.rs", 770),
    ("ruvi-modal/src/editing_kit.rs", 503),
    ("ruvi-modal/src/edits.rs", 944),
    ("ruvi-modal/src/ex.rs", 1444),
    ("ruvi-modal/src/ex_exec.rs", 762),
    ("ruvi-modal/src/grammar.rs", 1620),
    ("ruvi-modal/src/hints.rs", 611),
    ("ruvi-modal/src/insert.rs", 752),
    ("ruvi-modal/src/keymap_spec.rs", 562),
    ("ruvi-modal/src/keys.rs", 526),
    ("ruvi-modal/src/lib.rs", 948),
    ("ruvi-modal/src/lua_pattern.rs", 513),
    ("ruvi-modal/src/motions.rs", 2940),
    ("ruvi-modal/src/operators.rs", 741),
    ("ruvi-modal/src/scopes.rs", 1112),
    ("ruvi-modal/src/search.rs", 867),
    ("ruvi-modal/src/tests.rs", 949),
    ("ruvi-modal/tests/challenger_regressions.rs", 927),
    ("ruvi-modal/tests/oracle/grammar_and_visual.rs", 645),
    ("ruvi-modal/tests/oracle/mini_nvim.rs", 936),
    ("ruvi-modal/tests/wave2b_search_ex.rs", 645),
    ("ruvi-protocols/src/lsp/client.rs", 527),
    ("ruvi-protocols/src/lsp/refactor.rs", 606),
    ("ruvi-protocols/src/lsp/sync.rs", 1052),
    ("ruvi-protocols/src/lsp/tests.rs", 827),
    ("ruvi-protocols/src/plugin.rs", 764),
    ("ruvi-protocols/src/plugin_host/supervisor.rs", 897),
    ("ruvi-protocols/src/plugin_host/tests.rs", 592),
    ("ruvi-tui/src/tui/terminal.rs", 922),
    ("ruvi-tui/src/ui/grid.rs", 633),
    ("ruvi-tui/src/ui/render/bars.rs", 604),
    ("ruvi-tui/src/ui/render/mod.rs", 639),
    ("ruvi-tui/src/ui/overlays.rs", 578),
    ("ruvi-tui/src/ui/render/pane.rs", 1370),
    ("ruvi-tui/src/ui/render/theme.rs", 590),
    ("ruvi-tui/tests/wave2a_rendering.rs", 916),
    ("ruvi/src/cmdline_completion.rs", 526),
    ("ruvi/src/config.rs", 1181),
    ("ruvi/src/external_plugins/editor.rs", 651),
    ("ruvi/src/external_plugins/mod.rs", 1236),
    ("ruvi/src/external_plugins/views.rs", 822),
    ("ruvi/src/features/file_tree.rs", 2008),
    ("ruvi/src/features/packages.rs", 1292),
    ("ruvi/src/features/picker.rs", 863),
    ("ruvi/src/features/which_key.rs", 608),
    ("ruvi/src/help.rs", 554),
    ("ruvi/src/lsp/refactor.rs", 641),
    ("ruvi/src/lsp/sync.rs", 863),
    ("ruvi/src/main.rs", 941),
    ("ruvi/src/packages.rs", 519),
    ("ruvi/src/plugin.rs", 614),
    ("ruvi/src/tests.rs", 686),
    ("ruvi/src/theme.rs", 1059),
    ("ruvi/tests/challenger_regressions.rs", 606),
    ("ruvi/tests/sandbox_exec.rs", 532),
    ("ruvi/tests/wave2a_e2e.rs", 511),
    ("ruvi/tests/wave2b_e2e.rs", 575),
    ("ruvi/tests/wave2b_file_tree.rs", 930),
];

fn crates_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn rust_sources(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            rust_sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// Path relative to `crates/`, with `/` separators on every platform.
fn relative_name(path: &Path, root: &Path) -> String {
    let relative = path.strip_prefix(root).unwrap_or(path);
    let parts: Vec<_> = relative
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    parts.join("/")
}

fn line_count(text: &str) -> usize {
    text.lines().count()
}

#[test]
fn source_files_stay_under_the_line_limit() {
    let root = crates_dir();
    let mut files = Vec::new();
    for krate in [
        "ruvi",
        "ruvi-core",
        "ruvi-modal",
        "ruvi-tui",
        "ruvi-protocols",
    ] {
        for sub in ["src", "tests", "benches", "examples"] {
            rust_sources(&root.join(krate).join(sub), &mut files);
        }
    }
    assert_ne!(files, [] as [std::path::PathBuf; 0]);

    let mut problems = Vec::new();
    let mut seen_legacy = Vec::new();
    for file in &files {
        let name = relative_name(file, &root);
        let lines = line_count(&fs::read_to_string(file).unwrap());
        match LEGACY_FILES.iter().find(|(legacy, _)| *legacy == name) {
            Some(&(_, recorded)) => {
                seen_legacy.push(name.clone());
                if lines > recorded {
                    problems.push(format!(
                        "{name}: {lines} lines, grew past its legacy size of {recorded}; split it instead of adding to it"
                    ));
                } else if lines <= MAX_FILE_LINES {
                    problems.push(format!(
                        "{name}: now {lines} lines, within the limit; remove it from LEGACY_FILES"
                    ));
                }
            }
            None if lines > MAX_FILE_LINES => problems.push(format!(
                "{name}: {lines} lines, over the {MAX_FILE_LINES}-line limit; split it into smaller modules"
            )),
            None => {}
        }
    }
    for (legacy, _) in LEGACY_FILES {
        if !seen_legacy.iter().any(|seen| seen == legacy) {
            problems.push(format!(
                "{legacy}: listed in LEGACY_FILES but not found; remove the entry"
            ));
        }
    }

    assert!(
        problems.is_empty(),
        "file size rule (AGENTS.md rule 9):\n{}",
        problems.join("\n")
    );
}
