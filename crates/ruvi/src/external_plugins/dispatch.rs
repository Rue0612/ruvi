//! Serving incoming external plugin RPC calls (`ui/*`, `editor/*`, `packages/*`)
//! and converting host lifecycle events to protocol notifications.

use std::path::PathBuf;

use ruvi_core::editor::EditorState;
use ruvi_core::message_pager::{MessageSeverity, StatusMessage};
use ruvi_core::packages::plugin_manifest::valid_command_name;
use ruvi_core::plugin_api::EVENT_NAMES;
use ruvi_modal::ModalEngine;
use ruvi_protocols::jsonrpc::{ResponseError, error_codes};
use ruvi_protocols::plugin::{
    BufferRef, CommandRegisterParams, EditorEventParams, Level, MessageParams, StreamCloseParams,
    StreamOpenParams, StreamWriteParams, SubscribeParams, UiOpenResult, UiUpdateParams, View,
    ViewKind, ViewRef, methods,
};
use ruvi_protocols::plugin_host::HostCall;
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;

use super::home::HOME_VIEW;
use super::views::PluginViews;
use super::{Externals, diagnostics_set, editor, help_read, host_ui, invalid, to_value};
use crate::plugin::PluginEvent;

/// Whether `method` is served by [`Externals::serve_ui`].
pub(super) fn is_ui_method(method: &str) -> bool {
    matches!(
        method,
        methods::UI_OPEN
            | methods::UI_UPDATE
            | methods::UI_CLOSE
            | methods::UI_NOTIFY
            | methods::COMMAND_REGISTER
    )
}

fn parse<T: serde::de::DeserializeOwned>(params: &Value) -> Result<T, ResponseError> {
    serde_json::from_value(params.clone()).map_err(|err| invalid(err.to_string()))
}

/// Reads a call's parameters.
fn take_params<T: DeserializeOwned>(params: Value) -> Result<T, ResponseError> {
    serde_json::from_value(params).map_err(|err| {
        ResponseError::new(error_codes::INVALID_PARAMS, format!("bad params: {err}"))
    })
}

/// Turns a result into the JSON the plugin gets.
fn to_result<T: Serialize>(result: T) -> Result<Value, ResponseError> {
    serde_json::to_value(result)
        .map_err(|err| ResponseError::new(error_codes::INTERNAL_ERROR, err.to_string()))
}

/// The plugin-facing name and body of an editor event; `None` for the ones
/// plugins do not see.
pub(super) fn event_params(event: &PluginEvent) -> Option<(&'static str, EditorEventParams)> {
    let base = |event: &str| EditorEventParams::named(event);
    let file = |name: &'static str, buffer: ruvi_core::editor::BufferId, path: &PathBuf| {
        (
            name,
            EditorEventParams {
                buffer: Some(BufferRef(buffer.0)),
                path: Some(path.clone()),
                ..base(name)
            },
        )
    };
    Some(match event {
        PluginEvent::BufReadPost { buffer, path } => file("BufReadPost", *buffer, path),
        PluginEvent::BufWritePost { buffer, path } => file("BufWritePost", *buffer, path),
        PluginEvent::InsertEnter => ("InsertEnter", base("InsertEnter")),
        PluginEvent::InsertLeave => ("InsertLeave", base("InsertLeave")),
        PluginEvent::TextYankPost(_) => ("TextYankPost", base("TextYankPost")),
        PluginEvent::CursorHold => ("CursorHold", base("CursorHold")),
        PluginEvent::ColorScheme => ("ColorScheme", base("ColorScheme")),
        PluginEvent::FileDidRename { old_path, new_path } => (
            "FileDidRename",
            EditorEventParams {
                path: Some(new_path.clone()),
                old_path: Some(old_path.clone()),
                ..base("FileDidRename")
            },
        ),
        PluginEvent::KeyHints(_) => return None,
    })
}

impl Externals {
    /// Answers the `ui/*` and `command/register` calls of [`super::Update::ui_calls`].
    /// Returns the messages to show on the command line (`ui/notify`).
    pub fn serve_ui(
        &mut self,
        calls: Vec<HostCall>,
        views: &mut PluginViews,
        modal: &mut ModalEngine,
    ) -> Vec<StatusMessage> {
        let mut messages = Vec::new();
        for call in calls {
            let plugin = call.plugin.clone();
            let result = match call.method.as_str() {
                methods::UI_OPEN => parse::<View>(&call.params).and_then(|view| {
                    let id = if view.kind == ViewKind::Home {
                        self.ui.home.open(&plugin, view)
                    } else {
                        views.open(&plugin, view)
                    };
                    let id = id.map_err(invalid)?;
                    views.set_screen(self.screen);
                    let room = (id != HOME_VIEW).then(|| views.tell_room(id)).flatten();
                    Ok(to_value(&UiOpenResult {
                        view: id,
                        cols: room.map(|(cols, _)| cols),
                        rows: room.map(|(_, rows)| rows),
                    }))
                }),
                methods::UI_UPDATE => parse::<UiUpdateParams>(&call.params).and_then(|p| {
                    if p.view == HOME_VIEW {
                        self.ui.home.update(&plugin, p.content)
                    } else {
                        views.update(&plugin, p.view, p.content)
                    }
                    .map_err(invalid)?;
                    Ok(Value::Null)
                }),
                methods::UI_CLOSE => parse::<ViewRef>(&call.params).and_then(|p| {
                    if p.view == HOME_VIEW {
                        self.ui.home.close(&plugin)
                    } else {
                        views.close(&plugin, p.view)
                    }
                    .map_err(invalid)?;
                    Ok(Value::Null)
                }),
                methods::UI_NOTIFY => parse::<MessageParams>(&call.params).map(|p| {
                    let declared_cmds: Vec<&str> = self
                        .declared
                        .get(&plugin)
                        .map(|d| d.commands.iter().map(|c| c.name.as_str()).collect())
                        .unwrap_or_default();
                    if let Some(msg) = notify_message(&plugin, &declared_cmds, &p) {
                        messages.push(msg);
                    }
                    Value::Null
                }),
                methods::COMMAND_REGISTER => parse::<CommandRegisterParams>(&call.params)
                    .and_then(|p| self.register_command(&plugin, &p, modal)),
                other => Err(ResponseError::new(
                    error_codes::METHOD_NOT_FOUND,
                    format!("`{other}` is not a ui call"),
                )),
            };
            call.respond(result);
        }
        messages
    }

    /// `command/register`: adds `:<name>` for `plugin` while it runs.
    pub(super) fn register_command(
        &mut self,
        plugin: &str,
        params: &CommandRegisterParams,
        modal: &mut ModalEngine,
    ) -> Result<Value, ResponseError> {
        let name = params.name.as_str();
        if !valid_command_name(name) {
            return Err(invalid(format!(
                "`{name}` is not a valid command name: start with an uppercase letter, then letters and digits"
            )));
        }
        let key = (plugin.to_owned(), name.to_owned());
        let declared = self
            .declared
            .get(plugin)
            .is_some_and(|d| d.commands.iter().any(|c| c.name == name));
        if declared || self.registered.contains(&key) {
            return Ok(Value::Null);
        }
        if !modal.register_user_command(name, super::complete::registered_command(plugin, params)) {
            return Err(ResponseError::new(
                error_codes::REQUEST_FAILED,
                format!(":{name} is already a command"),
            ));
        }
        self.registered.insert(key);
        Ok(Value::Null)
    }

    /// Answers a call from a plugin. The host already checked that the method
    /// exists and that the plugin has the permission it needs.
    pub(super) fn serve(&mut self, call: HostCall, editor: &mut EditorState, modal: &ModalEngine) {
        let call = self.packages.serve(call);
        let Some(mut call) = call.and_then(|call| self.services.serve(call)) else {
            return;
        };
        // Every other call sees the text the queued stream writes produce,
        // in the order the plugins sent their calls.
        let sees_text = call.method.starts_with("editor/") || call.method.starts_with("review/");
        if sees_text && call.method != methods::EDITOR_STREAM_WRITE && self.streams.has_pending() {
            self.flush_streams(editor);
        }
        if host_ui::handles(&call.method) {
            self.serve_plugin_ui(call, editor);
            return;
        }
        let params = std::mem::take(&mut call.params);
        if call.method == methods::EDITOR_STREAM_WRITE {
            match take_params::<StreamWriteParams>(params) {
                Ok(p) => {
                    let stream = p.stream;
                    match self.streams.write(&call.plugin, &p) {
                        Ok(()) => self.writes.push((call, stream)),
                        Err(err) => call.respond(Err(err)),
                    }
                }
                Err(err) => call.respond(Err(err)),
            }
            return;
        }
        let result = match call.method.as_str() {
            methods::EDITOR_STATE => to_result(editor::state(editor, modal)),
            methods::EDITOR_DIAGNOSTICS => take_params(params)
                .and_then(|p| editor::handle_editor_diagnostics(editor, p))
                .and_then(to_result),
            methods::EDITOR_DIAGNOSTICS_SET => take_params(params)
                .and_then(|p| diagnostics_set::set(editor, &call.plugin, p))
                .map(|()| Value::Null),
            methods::EDITOR_TEXT => take_params(params)
                .and_then(|p| editor::text(editor, &p))
                .and_then(to_result),
            methods::HELP_TOPICS => to_result(help_read::topics()),
            methods::HELP_KEYS => {
                to_result(help_read::keys(modal, self.ui.chats.options.approve_key))
            }
            methods::EDITOR_EDIT => take_params(params)
                .and_then(|p| editor::edit(editor, &p))
                .and_then(to_result),
            methods::EDITOR_SUBSCRIBE => take_params::<SubscribeParams>(params).and_then(|p| {
                self.subscribe(&call.plugin, p)?;
                Ok(Value::Null)
            }),
            methods::EDITOR_STREAM_OPEN => take_params::<StreamOpenParams>(params)
                .and_then(|p| {
                    let buffer = ruvi_core::editor::BufferId(p.buffer.0);
                    let granted = &call.granted;
                    self.ui
                        .docked
                        .may_stream(editor, &call.plugin, buffer, granted)?;
                    self.streams.open(editor, &call.plugin, p)
                })
                .and_then(to_result),
            methods::EDITOR_STREAM_CLOSE => take_params::<StreamCloseParams>(params)
                .and_then(|p| self.streams.close(editor, &call.plugin, p))
                .map(|()| Value::Null),
            method => Err(ResponseError::new(
                error_codes::REQUEST_FAILED,
                format!("`{method}` is not available in this version of Ruvi yet"),
            )),
        };
        call.respond(result);
    }

    /// Applies the queued stream writes and answers their calls.
    pub(super) fn flush_streams(&mut self, editor: &mut EditorState) {
        if self.writes.is_empty() {
            return;
        }
        let results = self.streams.flush(editor);
        for (call, stream) in self.writes.drain(..) {
            let result = match results.get(&stream) {
                Some(Err(err)) => Err(err.clone()),
                _ => Ok(Value::Null),
            };
            call.respond(result);
        }
    }

    /// `editor/subscribe`: the events `plugin` receives from now on.
    fn subscribe(&mut self, plugin: &str, params: SubscribeParams) -> Result<(), ResponseError> {
        if let Some(unknown) = params
            .events
            .iter()
            .find(|e| !EVENT_NAMES.contains(&e.as_str()))
        {
            return Err(ResponseError::new(
                error_codes::INVALID_PARAMS,
                format!("unknown event `{unknown}`"),
            ));
        }
        self.host
            .set_subscription(plugin, params.events.into_iter().collect());
        Ok(())
    }
}

/// Converts a plugin `ui/notify` payload into a typed status message, or
/// `None` when `Level::Debug` is routed to logs only.
fn notify_message(
    plugin: &str,
    declared_commands: &[&str],
    params: &MessageParams,
) -> Option<StatusMessage> {
    let severity = match params.level {
        Level::Debug => {
            log::debug!("{plugin}: {}", params.message);
            return None;
        }
        Level::Info => MessageSeverity::Info,
        Level::Warn => MessageSeverity::Warn,
        Level::Error => MessageSeverity::Error,
    };
    Some(StatusMessage::new(
        format_plugin_message(plugin, declared_commands, &params.message),
        severity,
    ))
}

/// Prefixes `message` with `{plugin}: ` while stripping redundant leading
/// `{plugin}:` or `:{command}:` prefixes emitted by older plugin binaries.
fn format_plugin_message(plugin: &str, declared_commands: &[&str], message: &str) -> String {
    let body = strip_redundant_prefix(plugin, declared_commands, message);
    format!("{plugin}: {body}")
}

fn strip_redundant_prefix<'a>(
    plugin: &str,
    declared_commands: &[&str],
    message: &'a str,
) -> &'a str {
    let trimmed = message.trim_start();
    if let Some((head, rest)) = trimmed.split_once(':') {
        if head.eq_ignore_ascii_case(plugin) {
            return rest.trim_start();
        }
        if head.is_empty()
            && let Some((cmd, after)) = rest.split_once(':')
            && !cmd.is_empty()
            && matches_plugin_prefix(plugin, declared_commands, cmd)
        {
            return after.trim_start();
        }
    }
    message
}

fn matches_plugin_prefix(plugin: &str, declared_commands: &[&str], candidate: &str) -> bool {
    if candidate.eq_ignore_ascii_case(plugin) {
        return true;
    }
    if let Some(short) = plugin.strip_prefix("ruvi-")
        && candidate.eq_ignore_ascii_case(short)
    {
        return true;
    }
    declared_commands
        .iter()
        .any(|cmd| candidate.eq_ignore_ascii_case(cmd))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notify_preserves_severity_and_routes_debug_to_logs_only() {
        let debug = MessageParams {
            message: "trace detail".to_owned(),
            level: Level::Debug,
        };
        assert_eq!(notify_message("ruvi-mcp", &["Mcp"], &debug), None);

        for (level, expected) in [
            (Level::Info, MessageSeverity::Info),
            (Level::Warn, MessageSeverity::Warn),
            (Level::Error, MessageSeverity::Error),
        ] {
            let params = MessageParams {
                message: "status".to_owned(),
                level,
            };
            assert_eq!(
                notify_message("ruvi-mcp", &["Mcp"], &params),
                Some(StatusMessage::new("ruvi-mcp: status".to_owned(), expected))
            );
        }
    }

    #[test]
    fn format_plugin_message_deduplicates_matching_prefixes() {
        assert_eq!(
            format_plugin_message("ruvi-mcp", &["Mcp"], ":Mcp: listener stopped"),
            "ruvi-mcp: listener stopped"
        );
        assert_eq!(
            format_plugin_message("ruvi-harness", &["Harness"], ":Harness: still busy"),
            "ruvi-harness: still busy"
        );
        assert_eq!(
            format_plugin_message("ruvi-mcp", &[], "ruvi-mcp: already listening"),
            "ruvi-mcp: already listening"
        );
        assert_eq!(
            format_plugin_message("ruvi-harness", &["Harness"], ":Harness: unknown subcommand"),
            "ruvi-harness: unknown subcommand"
        );
        assert_eq!(
            format_plugin_message("ruvi-mcp", &["Mcp"], "listener stopped"),
            "ruvi-mcp: listener stopped"
        );
        // Non-matching prefixes are left intact.
        assert_eq!(
            format_plugin_message("ruvi-mcp", &["Mcp"], ":Other: note"),
            "ruvi-mcp: :Other: note"
        );
    }
}
