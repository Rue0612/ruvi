//! `browser/open`: a plugin has no way to start programs, so Ruvi opens the
//! web page, once the user has read the address and said yes (decision 0056).
//! `gx` follows the same rules (`app/web_page.rs`).

use std::path::Path;

use ruvi_core::editor::EditorState;
use ruvi_modal::ModalEngine;
use ruvi_protocols::jsonrpc::{ResponseError, error_codes};
use ruvi_protocols::plugin::{
    BrowserOpenParams, BrowserOpenResult, ConfirmChoice, ConfirmKind, UiConfirmParams, methods,
};
use ruvi_protocols::plugin_host::HostCall;
use serde_json::Value;

use super::chat_tab::is_in_chat;
use super::confirm::ConfirmReply;
use super::host_ui::PluginUi;
use super::take_params;
use super::{invalid, to_value};
use crate::app::copy::Copier;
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
pub(crate) const OPEN_LABEL: &str = "Open";
pub(crate) const COPY_LABEL: &str = "Copy the address";
pub(crate) const CANCEL_LABEL: &str = "Don't open";
const OPEN: &str = "open";
const COPY: &str = "copy";
const CANCEL: &str = "cancel";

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

    /// Gives a plugin the user's answer to its question. What the user has to
    /// know about it goes to the message line.
    pub(crate) fn answer(
        &self,
        reply: ConfirmReply<HostCall>,
        copier: &mut Copier,
        modal: &mut ModalEngine,
    ) {
        if reply.request_id.method == methods::BROWSER_OPEN {
            answer(reply, &self.browser, copier, modal);
        } else {
            reply.respond();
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
            choice(OPEN, OPEN_LABEL),
            choice(COPY, COPY_LABEL),
            choice(CANCEL, CANCEL_LABEL),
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
/// page with `command` when they said yes. The plugin isn't told that they
/// copied the address: for it, the page was not opened.
fn answer(
    reply: ConfirmReply<HostCall>,
    command: &[String],
    copier: &mut Copier,
    modal: &mut ModalEngine,
) {
    let call = reply.request_id;
    let choice = reply.result.choice.as_deref();
    let result = take_params::<BrowserOpenParams>(call.params.clone()).and_then(|params| {
        match choice {
            Some(OPEN) => start(&params.url, command).map_err(|err| {
                modal.show_error(not_opened(&err));
                ResponseError::new(error_codes::REQUEST_FAILED, err)
            })?,
            Some(COPY) => modal.set_status_message(Some(copier.copy(params.url))),
            _ => {}
        }
        let opened = choice == Some(OPEN);
        Ok(to_value(&BrowserOpenResult { opened }))
    });
    call.respond(result);
}

/// What the user reads when the browser didn't start because of `err`.
pub(crate) fn not_opened(err: &str) -> String {
    format!("The page was not opened: {err}")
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
mod tests;
