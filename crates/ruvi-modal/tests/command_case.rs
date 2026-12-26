//! Ex commands typed in any case (decision 0055).

use ruvi_modal::{
    CommandId, ExCommand, ModalEngine, UserCommand, find_user_command, parse_ex_command,
};

#[test]
fn a_built_in_runs_in_any_case() {
    for (typed, plain) in [
        (":PACKAGES", ":packages"),
        (":Packages", ":packages"),
        (":LspInfo", ":lspinfo"),
        (":W", ":w"),
        (":Q!", ":q!"),
        (":Help", ":help"),
        (":WINDO DiffThis", ":windo diffthis"),
        (":Confirm Q", ":confirm q"),
    ] {
        assert_eq!(
            parse_ex_command(typed).unwrap(),
            parse_ex_command(plain).unwrap(),
            "{typed}"
        );
    }
}

#[test]
fn an_argument_keeps_its_case() {
    assert_eq!(
        parse_ex_command(":E README.md").unwrap(),
        ExCommand::Edit(Some("README.md".to_owned()))
    );
    let ExCommand::Substitute(spec) = parse_ex_command(":%S/Foo/Bar/g").unwrap() else {
        panic!("not a substitute");
    };
    assert_eq!(
        (spec.pattern.as_str(), spec.replacement.as_str()),
        ("Foo", "Bar")
    );
    assert!(matches!(
        parse_ex_command(":SUBSTITUTE/a/b/").unwrap(),
        ExCommand::Substitute(_)
    ));
}

#[test]
fn tab_n_stays_the_previous_tab() {
    assert_eq!(parse_ex_command(":tabN").unwrap(), ExCommand::TabPrev);
    for typed in [":tabn", ":Tabn", ":TABN"] {
        assert_eq!(
            parse_ex_command(typed).unwrap(),
            ExCommand::TabNext,
            "{typed}"
        );
    }
}

#[test]
fn a_plugin_command_runs_in_any_case_and_owns_every_spelling() {
    let mut engine = ModalEngine::new();
    let command = UserCommand::new(CommandId::new("plugin.demo.HarnessMap"), "");
    assert!(engine.register_user_command("HarnessMap", command.clone()));

    for typed in ["harnessmap", "HARNESSMAP", "HarnessMap"] {
        let (name, _) = find_user_command(engine.user_commands(), typed).expect(typed);
        assert_eq!(name, "HarnessMap");
    }
    assert!(!engine.register_user_command("Harnessmap", command.clone()));
    assert!(!engine.register_user_command("Write", command.clone()));
    assert!(!engine.register_user_command("LSPINFO", command));
}
