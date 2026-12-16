use super::*;
use ruvi_modal::{CommandId, ModalError, UserCommand, parse_ex_command, parse_set_option};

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
        UserCommand {
            id: CommandId::new("plugin.ruvi-harness.Harness"),
            desc: "Agents and their worktrees".to_owned(),
        },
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
