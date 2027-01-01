//! Showing what the registers hold (`:reg`).

use std::fmt::Write as _;

use ruvi_core::registers::{RegisterKind, RegisterName};

use super::*;

/// The registers in Neovim's order.
const SHOWN: &str = "*+\"0123456789abcdefghijklmnopqrstuvwxyz-.:%#/";
/// Most characters shown of one register.
const MAX_SHOWN_CHARS: usize = 200;

impl ModalEngine {
    /// Shows the registers that hold something, or those of `names`. They may
    /// hold a password, so `:messages` doesn't keep them.
    pub(crate) fn show_registers(
        &mut self,
        names: &str,
        editor: &mut EditorState,
    ) -> DispatchOutcome {
        let wanted =
            |name: char| names.is_empty() || names.chars().any(|n| n.to_ascii_lowercase() == name);
        let mut shown = "Type Name Content".to_owned();
        for name in SHOWN.chars().filter(|&name| wanted(name)) {
            let register = RegisterName::parse(name);
            let Some(entry) = register.and_then(|r| self.read_register(editor, r)) else {
                continue;
            };
            let kind = match entry.kind {
                RegisterKind::Charwise => 'c',
                RegisterKind::Linewise => 'l',
                RegisterKind::Blockwise => 'b',
            };
            let _ = write!(shown, "\n  {kind}  \"{name}   {}", one_line(&entry.text));
        }
        self.status_message.prompt(shown);
        DispatchOutcome::Continue
    }
}

/// `text` on one line, as Neovim writes it: `^J` is a line break, `^I` a tab.
pub(super) fn one_line(text: &str) -> String {
    let mut line = String::new();
    for (index, ch) in text.chars().enumerate() {
        if index == MAX_SHOWN_CHARS {
            line.push('…');
            break;
        }
        match ch {
            '\u{7f}' => line.push_str("^?"),
            '\0'..='\u{1f}' => {
                line.push('^');
                line.push(char::from(ch as u8 + b'@'));
            }
            _ => line.push(ch),
        }
    }
    line
}
