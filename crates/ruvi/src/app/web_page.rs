//! `gx`: opens the web page that the text names, once the user has read its
//! address and said yes (decision 0143). The text may come from anyone, so
//! only the addresses that a plugin may ask for pass.

use ruvi_core::overlays::{DialogChoice, DialogKind, DialogSnapshot};
use ruvi_modal::OPEN_PAGE_COMMAND;

use super::dialog::{DialogOwner, DialogResolution};
use crate::external_plugins::browser;
use crate::*;

const OPEN_CHOICE: usize = 0;
const COPY_CHOICE: usize = 1;
const CANCEL_CHOICE: usize = 2;

/// The address that `cmd` names, when it is a `gx`.
fn address(cmd: &str) -> Option<&str> {
    cmd.strip_prefix(OPEN_PAGE_COMMAND)?.strip_prefix(' ')
}

pub(super) fn is_command(cmd: &str) -> bool {
    address(cmd).is_some()
}

/// Asks whether to open the page of `cmd`, or says why Ruvi won't.
pub(super) fn ask(
    cmd: &str,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    services: &mut RuntimeServices,
) {
    let Some(url) = address(cmd) else {
        return;
    };
    let Ok(host) = browser::host_of(url) else {
        modal.show_error(format!(
            "Ruvi opens only https:// pages of a site with a plain name: {url}"
        ));
        return;
    };
    let choices = vec![
        DialogChoice::approve(browser::OPEN_LABEL),
        DialogChoice::new(browser::COPY_LABEL, None),
        DialogChoice::new(browser::CANCEL_LABEL, None),
    ];
    let text = vec![format!("Site: {host}"), url.to_owned()];
    // The user has just asked for it, so <CR> opens it.
    let question = DialogSnapshot::new(browser::TITLE, text, choices, CANCEL_CHOICE)
        .of_kind(DialogKind::Caution)
        .select(OPEN_CHOICE);
    let owner = DialogOwner::WebPage(url.to_owned());
    services.dialog.open_host_question(editor, owner, question);
}

/// Opens `url` with the `browser` command when the user said yes, or copies it
/// when they chose that.
pub(super) fn answer(
    url: String,
    resolution: DialogResolution,
    command: &[String],
    services: &mut RuntimeServices,
    modal: &mut ModalEngine,
) {
    match resolution {
        DialogResolution::Chosen(OPEN_CHOICE) => {
            if let Err(err) = browser::start(&url, command) {
                modal.show_error(browser::not_opened(&err));
            }
        }
        DialogResolution::Chosen(COPY_CHOICE) => {
            modal.set_status_message(Some(services.copier.copy(url)));
        }
        _ => {}
    }
}

#[cfg(test)]
#[path = "web_page_tests.rs"]
mod tests;
