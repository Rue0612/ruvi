use super::*;
use ruvi_modal::{
    CmdlineCompleter, CommandId, ModalError, UserCommand, parse_ex_command, parse_set_option,
};

fn none() -> UserCommands {
    UserCommands::new()
}

fn texts(r: Option<CompletionResult>) -> Vec<String> {
    r.map(|r| r.items.into_iter().map(|i| i.text).collect())
        .unwrap_or_default()
}

#[test]
fn every_listed_command_and_alias_is_known_to_the_parser() {
    for c in COMMANDS {
        for name in std::iter::once(&c.name).chain(c.aliases.iter()) {
            let known = !matches!(parse_ex_command(name), Err(ModalError::UnknownCommand(_)));
            assert!(known, "`:{name}` is listed but the parser rejects it");
        }
    }
}

#[test]
fn every_parser_command_and_alias_is_in_cmdline_completion() {
    for &name in ruvi_modal::EX_COMMAND_NAMES {
        let known = !matches!(parse_ex_command(name), Err(ModalError::UnknownCommand(_)));
        assert!(
            known,
            "`:{name}` is in EX_COMMAND_NAMES but the parser rejects it"
        );
        let entry = find_command(name);
        assert!(
            entry.is_some(),
            "`:{name}` is accepted by parse_ex_command but missing from COMMANDS"
        );
        assert!(
            !entry.unwrap().desc.is_empty(),
            "`:{name}` has an empty completion description"
        );
    }
}

#[test]
fn lifecycle_and_previously_missing_commands_complete_with_descriptions() {
    let c = ExCompleter::new();
    for (query, expected) in [
        ("LspRename", "LspRename"),
        ("LspInfo", "LspInfo"),
        ("LspRestart", "LspRestart"),
        ("Trust", "Trust"),
        ("Plugins", "Plugins"),
        ("PluginRestart", "PluginRestart"),
        ("wa", "wall"),
        ("wall", "wall"),
        ("windo", "windo"),
    ] {
        let res = c
            .complete_at(query, 0, &none(), 10)
            .unwrap_or_else(|| panic!("expected completion for `:{query}`"));
        assert_eq!(res.items[0].text, expected, "query={query}");
        assert!(
            !res.items[0].detail.is_empty(),
            "expected description for `:{expected}`"
        );
    }
}

#[test]
fn every_listed_option_is_known_to_the_parser() {
    for (name, short, _) in OPTIONS {
        for n in [name, short].into_iter().filter(|n| !n.is_empty()) {
            let arg = match *name {
                "inccommand" => format!("{n}=split"),
                "tabstop" | "shiftwidth" | "scrolloff" => format!("{n}=4"),
                _ => (*n).to_owned(),
            };
            assert!(parse_set_option(&arg).is_ok(), "`:set {arg}` fails");
        }
    }
}

#[test]
fn empty_line_lists_commands_in_table_order() {
    let c = ExCompleter::new();
    let got = texts(c.complete_at("", 0, &none(), 3));
    assert_eq!(got, ["quit", "quit!", "qall"]);
}

#[test]
fn short_names_match_and_exact_beats_fuzzy() {
    let c = ExCompleter::new();
    assert_eq!(texts(c.complete_at("w", 0, &none(), 5))[0], "write");
    assert_eq!(texts(c.complete_at("bn", 0, &none(), 5))[0], "bnext");
    assert_eq!(texts(c.complete_at("wq", 0, &none(), 5))[0], "wq");
    // Prefix matches come before looser subsequence matches.
    let got = texts(c.complete_at("tabn", 0, &none(), 5));
    assert_eq!(got[0], "tabnext");
}

#[test]
fn ranges_and_substitute_have_no_popup() {
    let c = ExCompleter::new();
    assert!(c.complete_at("%s/a/b/", 0, &none(), 5).is_none());
    assert!(c.complete_at("1,5", 0, &none(), 5).is_none());
}

#[test]
fn set_completes_option_names_after_the_last_word() {
    let c = ExCompleter::new();
    let r = c.complete_at("set nu wr", 0, &none(), 5).unwrap();
    assert_eq!(r.start, 7);
    assert_eq!(r.items[0].text, "wrap");
    assert!(c.complete_at("set ts=", 0, &none(), 5).is_none());
}

#[test]
fn help_completes_tags_and_confirm_nests() {
    let c = ExCompleter::new();
    let r = c.complete_at("help whic", 0, &none(), 5).unwrap();
    assert_eq!(r.start, 5);
    assert_ne!(r.items, [] as [_; 0]);
    let r = c.complete_at("confirm wq", 0, &none(), 5).unwrap();
    assert_eq!(r.start, 8);
    assert_eq!(r.items[0].text, "wq");
}

#[test]
fn files_complete_the_last_path_segment() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("src")).unwrap();
    std::fs::write(dir.path().join("src/main.rs"), "").unwrap();
    std::fs::write(dir.path().join("src/.hidden"), "").unwrap();
    let c = ExCompleter::new();
    let line = format!("edit {}/src/ma", dir.path().display());
    let r = c.complete_at(&line, 0, &none(), 5).unwrap();
    assert_eq!(texts(Some(r.clone())), ["main.rs"]);
    assert_eq!(
        &line[..r.start],
        format!("edit {}/src/", dir.path().display())
    );
    let line = format!("e {}/src/", dir.path().display());
    assert_eq!(texts(c.complete_at(&line, 0, &none(), 5)), ["main.rs"]);
}

/// Plugin commands (`:Harness`) must be offered like built-ins, with their
/// description, or users cannot discover them from `:` (Rue, 2026-12-16).
#[test]
fn plugin_commands_complete_with_their_description() {
    let mut user = UserCommands::new();
    user.insert(
        "Harness".to_owned(),
        UserCommand::new(
            CommandId::new("plugin.ruvi-harness.Harness"),
            "Agents and their worktrees",
        ),
    );
    let c = ExCompleter::new();
    let r = c.complete_at("Har", 0, &user, 5).unwrap();
    assert_eq!(r.items[0].text, "Harness");
    assert_eq!(r.items[0].detail, "Agents and their worktrees");
    // Built-ins keep their place: plugin commands come after them.
    let got = texts(c.complete_at("", 0, &user, 500));
    assert_eq!(got.last().map(String::as_str), Some("Harness"));
    assert_eq!(got[0], "quit");
    // `:confirm` nests into plugin commands too.
    let r = c.complete_at("confirm Harn", 0, &user, 5).unwrap();
    assert_eq!(r.items[0].text, "Harness");
}

fn value(text: &str, detail: &str) -> CompletionItem {
    CompletionItem {
        text: text.to_owned(),
        label: String::new(),
        detail: detail.to_owned(),
    }
}

/// `:Harness` as the ruvi-harness plugin declares it: subcommands known in
/// advance, agent ids only the running plugin knows.
fn harness(complete: bool) -> UserCommands {
    let mut command = UserCommand::new(CommandId::new("plugin.ruvi-harness.Harness"), "Agents");
    command.args = vec![
        value("new", "Create an agent"),
        value("list", "List agents"),
        value("open", "Open an agent's worktree"),
    ];
    command.complete = complete;
    let mut user = UserCommands::new();
    user.insert("Harness".to_owned(), command);
    user
}

/// The declared values complete the first argument at once, ranked by what
/// is typed, and never a later one (they are subcommands).
#[test]
fn declared_plugin_args_complete_the_first_argument() {
    let c = ExCompleter::new();
    let user = harness(false);
    let r = c.complete_at("Harness ", 0, &user, 10).unwrap();
    assert_eq!(r.start, 8);
    assert_eq!(texts(Some(r.clone())), ["new", "list", "open"]);
    assert_eq!(r.items[0].detail, "Create an agent");
    let r = c.complete_at("Harness li", 0, &user, 10).unwrap();
    assert_eq!((r.start, r.items[0].text.as_str()), (8, "list"));
    assert!(c.complete_at("Harness open cl", 0, &user, 10).is_none());
    assert!(c.take_query().is_none(), "complete = false never asks");
}

/// With `complete = true` one question goes out per argument position, the
/// answer is ranked locally as the user types, and `:` opened again asks
/// again (values like agent ids change).
#[test]
fn plugins_are_asked_once_per_argument_and_answers_merge() {
    let c = ExCompleter::new();
    let user = harness(true);
    assert!(c.complete_at("Harness open ", 0, &user, 10).is_none());
    let query = c.take_query().expect("a question for the plugin");
    assert_eq!(query.command.as_str(), "plugin.ruvi-harness.Harness");
    assert_eq!(
        (query.name.as_str(), query.args.as_str()),
        ("Harness", "open ")
    );
    assert!(c.complete_at("Harness open c", 0, &user, 10).is_none());
    assert!(
        c.take_query().is_none(),
        "same argument, no second question"
    );

    c.answer(
        &query,
        vec![value("claude-1", "running"), value("codex-2", "idle")],
    );
    let r = c.complete_at("Harness open cl", 0, &user, 10).unwrap();
    assert_eq!(r.start, 13);
    assert_eq!(r.items[0].text, "claude-1");
    assert_eq!(r.items[0].detail, "running");

    // The first argument merges declared values and the answer, no duplicates.
    let first = c.complete_at("Harness ", 0, &user, 10);
    let first_query = c.take_query().unwrap();
    assert_eq!(texts(first), ["new", "list", "open"]);
    c.answer(
        &first_query,
        vec![value("list", "dup"), value("stop", "Stop")],
    );
    let got = texts(c.complete_at("Harness ", 0, &user, 10));
    assert_eq!(got, ["new", "list", "open", "stop"]);

    c.reset();
    assert!(c.complete_at("Harness open cl", 0, &user, 10).is_none());
    assert!(c.take_query().is_some(), "asked again after reset");
}

#[test]
fn lsp_restart_completes_live_server_names_with_status_details() {
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};

    use ruvi_protocols::lsp::ServerKey;
    use ruvi_protocols::lsp::sync::LspStatus;

    let state = Arc::new(Mutex::new(LspStatus {
        configured: vec![
            ("rust_analyzer".into(), vec!["rust".into()]),
            ("taplo".into(), vec!["toml".into()]),
        ],
        running: vec![(
            ServerKey {
                name: "rust_analyzer".into(),
                root: PathBuf::from("/proj"),
            },
            2,
        )],
        failed: vec![(
            ServerKey {
                name: "lua_ls".into(),
                root: PathBuf::from("/lua"),
            },
            "binary not found".into(),
        )],
        ..LspStatus::default()
    }));
    let sources = LifecycleSources::default();
    let reader = Arc::clone(&state);
    sources.set_lsp(Some(Arc::new(move || reader.lock().unwrap().clone())));
    let c = ExCompleter::with_lifecycle(sources);

    let all = c.complete_at("LspRestart ", 0, &none(), 10).unwrap();
    assert_eq!(all.start, 11);
    assert_eq!(
        texts(Some(all.clone())),
        ["lua_ls", "rust_analyzer", "taplo"]
    );
    assert_eq!(all.items[0].detail, "failed: binary not found");
    assert_eq!(all.items[1].detail, "running (2 open buffers)");
    assert_eq!(all.items[2].detail, "configured (toml)");

    let filtered = c.complete_at("LspRestart rust", 0, &none(), 10).unwrap();
    assert_eq!(filtered.start, 11);
    assert_eq!(filtered.items[0].text, "rust_analyzer");

    // Second argument is not completed.
    assert!(
        c.complete_at("LspRestart rust_analyzer ", 0, &none(), 10)
            .is_none()
    );

    // Live updates are reflected without rebuilding the completer.
    state.lock().unwrap().starting.push(ServerKey {
        name: "gopls".into(),
        root: PathBuf::from("/go"),
    });
    let updated = c.complete_at("LspRestart go", 0, &none(), 10).unwrap();
    assert_eq!(updated.items[0].text, "gopls");
    assert_eq!(updated.items[0].detail, "starting");
}

#[test]
fn plugin_restart_completes_declared_plugins_with_live_status() {
    use std::collections::{BTreeMap, BTreeSet};
    use std::sync::{Arc, Mutex};

    use ruvi_protocols::plugin_host::{PluginState, PluginStatus};

    let mut initial = BTreeMap::new();
    initial.insert(
        "ruvi-harness".to_owned(),
        PluginStatus {
            state: PluginState::Quarantined,
            crashes: 4,
            last_error: Some("stopped".into()),
            subscribed: BTreeSet::new(),
        },
    );
    initial.insert(
        "ruvi-home".to_owned(),
        PluginStatus {
            state: PluginState::Running,
            crashes: 0,
            last_error: None,
            subscribed: BTreeSet::new(),
        },
    );

    let state = Arc::new(Mutex::new(initial));
    let sources = LifecycleSources::default();
    let reader = Arc::clone(&state);
    sources.set_plugins(Some(Arc::new(move || reader.lock().unwrap().clone())));
    let c = ExCompleter::with_lifecycle(sources);

    let all = c.complete_at("PluginRestart ", 0, &none(), 10).unwrap();
    assert_eq!(all.start, 14);
    assert_eq!(texts(Some(all.clone())), ["ruvi-harness", "ruvi-home"]);
    assert_eq!(all.items[0].detail, "quarantined (crashes=4)");
    assert_eq!(all.items[1].detail, "running");

    let filtered = c.complete_at("PluginRestart har", 0, &none(), 10).unwrap();
    assert_eq!(filtered.start, 14);
    assert_eq!(filtered.items[0].text, "ruvi-harness");

    assert!(
        c.complete_at("PluginRestart ruvi-home ", 0, &none(), 10)
            .is_none()
    );

    // Live transition from Quarantined to Running updates the popup detail.
    state.lock().unwrap().get_mut("ruvi-harness").unwrap().state = PluginState::Running;
    let updated = c.complete_at("PluginRestart har", 0, &none(), 10).unwrap();
    assert_eq!(updated.items[0].detail, "running");
}
