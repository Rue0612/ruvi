//! Parsing and dispatch tests for lifecycle Ex commands (`:Trust`, `:LspInfo`,
//! `:LspRestart`, `:Plugins`, `:PluginRestart`).

use ruvi_core::editor::EditorState;
use ruvi_modal::{
    Action, CommandId, DispatchOutcome, ExCommand, LSP_INFO_COMMAND, LSP_RESTART_COMMAND,
    LSP_TRUST_COMMAND, ModalEngine, ModalError, PLUGIN_RESTART_COMMAND, PLUGINS_INFO_COMMAND,
    parse_ex_command,
};

#[test]
fn lifecycle_ex_commands_parse_optional_and_no_arg_forms() {
    assert_eq!(parse_ex_command(":Trust").unwrap(), ExCommand::Trust(None));
    assert_eq!(
        parse_ex_command(":Trust /tmp/proj").unwrap(),
        ExCommand::Trust(Some("/tmp/proj".to_owned()))
    );
    assert_eq!(parse_ex_command(":LspInfo").unwrap(), ExCommand::LspInfo);
    assert!(parse_ex_command(":LspInfo extra").is_err());
    assert_eq!(
        parse_ex_command(":LspRestart").unwrap(),
        ExCommand::LspRestart(None)
    );
    assert_eq!(
        parse_ex_command(":LspRestart rust_analyzer").unwrap(),
        ExCommand::LspRestart(Some("rust_analyzer".to_owned()))
    );
    assert_eq!(parse_ex_command(":Plugins").unwrap(), ExCommand::Plugins);
    assert!(parse_ex_command(":Plugins extra").is_err());
    assert_eq!(
        parse_ex_command(":PluginRestart").unwrap(),
        ExCommand::PluginRestart(None)
    );
    assert_eq!(
        parse_ex_command(":PluginRestart ruvi-harness").unwrap(),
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
