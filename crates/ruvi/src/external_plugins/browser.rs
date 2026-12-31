//! `browser/open`: a plugin has no way to start programs, so Ruvi opens the
//! web page, once the user has read the address and said yes (decision 0056).
//! `gx` follows the same rules (`app/web_page.rs`).

use std::path::Path;

use ruvi_core::editor::{ClipboardError, EditorState};
use ruvi_core::registers::{RegisterEntry, RegisterKind};
use ruvi_protocols::jsonrpc::{ResponseError, error_codes};
use ruvi_protocols::plugin::{
    BrowserOpenParams, BrowserOpenResult, ConfirmChoice, ConfirmKind, UiConfirmParams, methods,
};
use ruvi_protocols::plugin_host::HostCall;
use ruvi_tui::ui::Frontend;
use serde_json::Value;

use super::chat_tab::is_in_chat;
use super::confirm::ConfirmReply;
use super::host_ui::PluginUi;
use super::take_params;
use super::{invalid, to_value};
use crate::features::external_term::spawn_detached;

/// Longest address, so the question fits on a small screen.
const MAX_URL_CHARS: usize = 1_000;
const SCHEME: &str = "https://";
/// What ends the host in an address.
const HOST_END: [char; 3] = ['/', '?', '#'];
/// Replaced by the address in the `browser` command.
const URL_PLACEHOLDER: &str = "{url}";
/// The browser starts here: a program may trust files of the folder it
/// starts in, and the project isn't trusted.
const START_DIR: &str = "/";

pub(crate) const TITLE: &str = "Open this page in your browser?";
const OPEN: &str = "open";
const CANCEL: &str = "cancel";
const COPY: &str = "copy";

impl PluginUi {
    /// Puts the question of `call` to the user, who answers it later. Gives
    /// back a call that asks nothing.
    pub(super) fn ask_user(
        &mut self,
        editor: &mut EditorState,
        call: HostCall,
    ) -> Option<HostCall> {
        match call.method.as_str() {
            methods::BROWSER_OPEN => {
                let question = question(call.params.clone());
                self.confirms.enqueue_question(call, question);
            }
            methods::UI_CONFIRM if is_in_chat(&call.params) => self.chats.ask(editor, call),
            methods::UI_CONFIRM => {
                self.confirms.enqueue_host_call(call);
            }
            _ => return Some(call),
        }
        None
    }

    /// Gives a plugin the user's answer to its question and returns any
    /// user-facing status message (such as a browser launch warning or copy
    /// confirmation).
    pub(crate) fn answer(
        &self,
        reply: ConfirmReply<HostCall>,
        editor: &mut EditorState,
        frontend: Option<&mut dyn Frontend>,
    ) -> Option<String> {
        if reply.request_id.method == methods::BROWSER_OPEN {
            answer(reply, &self.browser, editor, frontend)
        } else {
            reply.respond();
            None
        }
    }
}

/// The question that `browser/open` puts to the user.
fn question(params: Value) -> Result<UiConfirmParams, ResponseError> {
    let url = take_params::<BrowserOpenParams>(params)?.url;
    let host = host_of(&url).map_err(invalid)?;
    let choice = |id: &str, label: &str| ConfirmChoice {
        id: id.to_owned(),
        label: label.to_owned(),
        shortcut: None,
    };
    Ok(UiConfirmParams {
        title: TITLE.to_owned(),
        message: format!("Site: {host}\n{url}"),
        choices: vec![
            choice(OPEN, "Open"),
            choice(CANCEL, "Don't open"),
            choice(COPY, "Copy URL"),
        ],
        kind: ConfirmKind::Caution,
        cancel_id: Some(CANCEL.to_owned()),
        approve_id: Some(OPEN.to_owned()),
        ..UiConfirmParams::default()
    })
}

/// The site of `url`, or why Ruvi won't open it. Only plain `https`
/// addresses whose site can't be mistaken for another pass.
pub(crate) fn host_of(url: &str) -> Result<&str, String> {
    let rest = url
        .strip_prefix(SCHEME)
        .ok_or_else(|| format!("`url` must start with `{SCHEME}`"))?;
    if url.len() > MAX_URL_CHARS {
        return Err(format!("`url` exceeds {MAX_URL_CHARS} chars"));
    }
    let plain =
        |ch: char| ch.is_ascii_graphic() && !matches!(ch, '"' | '\'' | '`' | '<' | '>' | '\\');
    if !url.chars().all(plain) {
        return Err("`url` has characters an address must encode".to_owned());
    }
    let host = rest.split(HOST_END).next().unwrap_or_default();
    // No user, port or raw IPv6: `https://claude.ai@evil.com` is evil.com.
    let label = |part: &str| {
        !part.is_empty()
            && part
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == '-')
    };
    if !host.contains('.') || !host.split('.').all(label) {
        return Err("`url` must name its site by a plain host name".to_owned());
    }
    Ok(host)
}

/// Answers a `browser/open` whose question the user answered, opening the
/// page with `command` when they said yes or copying the address when they
/// chose Copy URL.
fn answer(
    reply: ConfirmReply<HostCall>,
    command: &[String],
    editor: &mut EditorState,
    frontend: Option<&mut dyn Frontend>,
) -> Option<String> {
    let call = reply.request_id;
    let (response, status) = resolve_answer(
        reply.result.choice.as_deref(),
        &call.params,
        command,
        editor,
        frontend,
    );
    call.respond(response);
    status
}

fn resolve_answer(
    choice: Option<&str>,
    params: &Value,
    command: &[String],
    editor: &mut EditorState,
    frontend: Option<&mut dyn Frontend>,
) -> (Result<Value, ResponseError>, Option<String>) {
    match choice {
        Some(OPEN) => open(params, command),
        Some(COPY) => match validated_url(params) {
            Ok(url) => {
                let status = copy_url(&url, editor, frontend);
                (
                    Ok(to_value(&BrowserOpenResult { opened: false })),
                    Some(status),
                )
            }
            Err(rpc_err) => (Err(rpc_err), None),
        },
        _ => (Ok(to_value(&BrowserOpenResult { opened: false })), None),
    }
}

fn validated_url(params: &Value) -> Result<String, ResponseError> {
    let url = take_params::<BrowserOpenParams>(params.clone())?.url;
    host_of(&url).map_err(invalid)?;
    Ok(url)
}

fn copy_url(url: &str, editor: &mut EditorState, frontend: Option<&mut dyn Frontend>) -> String {
    match editor.clipboard_mut().set_text(url) {
        Ok(()) => return "Copied URL to clipboard".to_owned(),
        Err(ClipboardError::Unavailable(_) | ClipboardError::Failed(_)) => {}
    }
    if let Some(fe) = frontend
        && fe.write_osc52(url).is_ok()
    {
        return "Copied URL to clipboard (OSC 52)".to_owned();
    }
    editor.yank_to_register(
        None,
        RegisterEntry {
            text: url.to_owned(),
            kind: RegisterKind::Charwise,
            block_width: None,
        },
    );
    "WARN Clipboard copy failed; URL saved to unnamed register. Set `browser` in config.toml"
        .to_owned()
}

fn open(params: &Value, command: &[String]) -> (Result<Value, ResponseError>, Option<String>) {
    let url = match validated_url(params) {
        Ok(url) => url,
        Err(err) => return (Err(err), None),
    };
    match spawn_detached(command, (URL_PLACEHOLDER, &url), Path::new(START_DIR)) {
        Ok(()) => (Ok(to_value(&BrowserOpenResult { opened: true })), None),
        Err(err) => {
            let program = command.first().map_or("browser", String::as_str);
            let rpc_err = ResponseError::new(
                error_codes::REQUEST_FAILED,
                format!("could not start `{program}`: {err}"),
            );
            let status = format!(
                "WARN {program}: could not open browser ({err}); set `browser` in config.toml"
            );
            (Err(rpc_err), Some(status))
        }
    }
}

/// Opens `url`, which [`host_of`] accepted and the user agreed to, with the
/// `browser` command.
pub(crate) fn start(url: &str, command: &[String]) -> Result<(), String> {
    spawn_detached(command, (URL_PLACEHOLDER, url), Path::new(START_DIR)).map_err(|err| {
        let program = command.first().map_or("browser", String::as_str);
        format!("could not start `{program}`: {err}")
    })
}

#[cfg(test)]
#[path = "browser_tests.rs"]
pub(super) mod tests;
