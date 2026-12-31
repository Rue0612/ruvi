//! Parsing and dispatch tests for lifecycle Ex commands (`:trust`, `:lspinfo`,
//! `:lsprestart`, `:plugins`, `:pluginrestart`).

use ruvi_core::editor::EditorState;
use ruvi_modal::{
    Action, CHECK_HEALTH_COMMAND, CommandId, DispatchOutcome, ExCommand, LSP_INFO_COMMAND,
    LSP_RESTART_COMMAND, LSP_TRUST_COMMAND, ModalEngine, ModalError, PLUGIN_RESTART_COMMAND,
    PLUGINS_INFO_COMMAND, parse_ex_command,
};

#[test]
fn lifecycle_ex_commands_parse_optional_and_no_arg_forms() {
    assert_eq!(parse_ex_command(":trust").unwrap(), ExCommand::Trust(None));
    assert_eq!(
        parse_ex_command(":trust /tmp/proj").unwrap(),
        ExCommand::Trust(Some("/tmp/proj".to_owned()))
    );
    assert_eq!(parse_ex_command(":lspinfo").unwrap(), ExCommand::LspInfo);
    for typed in [":checkhealth", ":CheckHealth", ":che"] {
        assert_eq!(parse_ex_command(typed).unwrap(), ExCommand::CheckHealth);
    }
    assert!(parse_ex_command(":lspinfo extra").is_err());
    assert_eq!(
        parse_ex_command(":lsprestart").unwrap(),
        ExCommand::LspRestart(None)
    );
    assert_eq!(
        parse_ex_command(":lsprestart rust_analyzer").unwrap(),
        ExCommand::LspRestart(Some("rust_analyzer".to_owned()))
    );
    assert_eq!(parse_ex_command(":plugins").unwrap(), ExCommand::Plugins);
    assert!(parse_ex_command(":plugins extra").is_err());
    assert_eq!(
        parse_ex_command(":pluginrestart").unwrap(),
        ExCommand::PluginRestart(None)
    );
    assert_eq!(
        parse_ex_command(":pluginrestart ruvi-harness").unwrap(),
        ExCommand::PluginRestart(Some("ruvi-harness".to_owned()))
    );
    assert!(matches!(
        parse_ex_command(":windo"),
        Err(ModalError::InvalidCommandArgs(_))
    ));
}

#[test]
fn lifecycle_ex_commands_dispatch_expected_custom_command_ids() {
    let mut modal = ModalEngine::new();
    let mut editor = EditorState::new();
    for (cmd, expected) in [
        (ExCommand::Trust(None), LSP_TRUST_COMMAND.to_owned()),
        (
            ExCommand::Trust(Some("/tmp/p".into())),
            format!("{LSP_TRUST_COMMAND} /tmp/p"),
        ),
        (ExCommand::CheckHealth, CHECK_HEALTH_COMMAND.to_owned()),
        (ExCommand::LspInfo, LSP_INFO_COMMAND.to_owned()),
        (ExCommand::LspRestart(None), LSP_RESTART_COMMAND.to_owned()),
        (
            ExCommand::LspRestart(Some("taplo".into())),
            format!("{LSP_RESTART_COMMAND} taplo"),
        ),
        (ExCommand::Plugins, PLUGINS_INFO_COMMAND.to_owned()),
        (
            ExCommand::PluginRestart(None),
            PLUGIN_RESTART_COMMAND.to_owned(),
        ),
        (
            ExCommand::PluginRestart(Some("demo".into())),
            format!("{PLUGIN_RESTART_COMMAND} demo"),
        ),
    ] {
        let out = modal
            .execute_action(Action::RunEx(cmd), &mut editor)
            .unwrap();
        assert_eq!(out, DispatchOutcome::Custom(CommandId::new(expected)));
    }
}
