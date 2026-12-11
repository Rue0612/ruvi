//! Shows the answers to `K` (hover) and the "go to" keys (`grd`, `grr`, ...).
//!
//! The servers are asked on the sync thread ([`LspSync::request`]); this
//! module turns what comes back into an editor action: a float for hover, a
//! jump for a single location, the quickfix list for several.
//!
//! [`LspSync::request`]: crate::lsp_sync::LspSync::request

use ruvi_core::coords::BufferRow;
use ruvi_core::editor::{EditorState, QfWindowKind};
use ruvi_core::quickfix::{DiagSeverity, QuickfixEntry};
use ruvi_protocols::lsp::navigate::{NavKind, NavLocation, NavOutcome};

/// Widest hover line before it wraps.
const HOVER_WIDTH: usize = 76;

/// Tallest hover float, in lines.
const HOVER_LINES: usize = 30;

/// The key commands this module answers, bound in [`register_keymaps`].
const COMMANDS: [(&str, &str, NavKind, &str); 7] = [
    ("K", "lsp.hover", NavKind::Hover, "LSP: Hover documentation"),
    (
        "grd",
        "lsp.definition",
        NavKind::Definition,
        "LSP: [G]oto [D]efinition",
    ),
    (
        "gd",
        "lsp.definition",
        NavKind::Definition,
        "LSP: [G]oto [D]efinition",
    ),
    (
        "grD",
        "lsp.declaration",
        NavKind::Declaration,
        "LSP: [G]oto [D]eclaration",
    ),
    (
        "gri",
        "lsp.implementation",
        NavKind::Implementation,
        "LSP: [G]oto [I]mplementation",
    ),
    (
        "grt",
        "lsp.type_definition",
        NavKind::TypeDefinition,
        "LSP: [G]oto [T]ype Definition",
    ),
    (
        "grr",
        "lsp.references",
        NavKind::References,
        "LSP: [G]oto [R]eferences",
    ),
];

/// Binds `K`, `gd` and the `gr*` keys in Normal mode.
pub fn register_keymaps(registry: &mut ruvi_modal::KeymapRegistry) {
    use ruvi_modal::{Action, CommandId, KeyScope, Mode};
    for (keys, command, _, desc) in COMMANDS {
        let _ = registry.bind_notation(
            KeyScope::Global(Mode::Normal),
            keys,
            Action::Custom(CommandId::new(command)),
            desc,
        );
    }
}

/// The request a custom command id stands for, if it is one of ours.
#[must_use]
pub fn kind_of_command(command: &str) -> Option<NavKind> {
    COMMANDS
        .iter()
        .find(|(_, id, _, _)| *id == command)
        .map(|(_, _, kind, _)| *kind)
}

/// Hover Markdown as float lines: code fences are dropped, rules become a
/// line of dashes and long lines wrap at word boundaries.
#[must_use]
pub fn hover_lines(markdown: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut in_code = false;
    for line in markdown.lines() {
        let trimmed = line.trim_end();
        if trimmed.trim_start().starts_with("```") {
            in_code = !in_code;
            continue;
        }
        if !in_code && matches!(trimmed.trim(), "---" | "***" | "___") {
            out.push("─".repeat(HOVER_WIDTH.min(20)));
        } else if in_code {
            out.push(trimmed.to_owned());
        } else {
            wrap(trimmed, &mut out);
        }
    }
    while out.first().is_some_and(String::is_empty) {
        out.remove(0);
    }
    while out.last().is_some_and(String::is_empty) {
        out.pop();
    }
    // Two blank lines in a row add nothing.
    out.dedup_by(|a, b| a.is_empty() && b.is_empty());
    if out.len() > HOVER_LINES {
        out.truncate(HOVER_LINES - 1);
        out.push("…".to_owned());
    }
    out
}

fn wrap(line: &str, out: &mut Vec<String>) {
    if line.chars().count() <= HOVER_WIDTH {
        out.push(line.to_owned());
        return;
    }
    let mut current = String::new();
    for word in line.split(' ') {
        let width = current.chars().count();
        if width > 0 && width + 1 + word.chars().count() > HOVER_WIDTH {
            out.push(std::mem::take(&mut current));
        }
        if !current.is_empty() {
            current.push(' ');
        }
        current.push_str(word);
    }
    out.push(current);
}

/// Applies an answer to the editor. Returns the message to show, if any.
pub fn show(editor: &mut EditorState, kind: NavKind, outcome: NavOutcome) -> Option<String> {
    match outcome {
        NavOutcome::Hover(markdown) => {
            editor.open_text_float("Hover", hover_lines(&markdown));
            None
        }
        NavOutcome::Locations(found) => show_locations(editor, kind, &found),
        NavOutcome::Nothing => Some(format!("No {} found", kind.label())),
        NavOutcome::Unsupported => Some(format!("No language server gives {}", kind.label())),
        NavOutcome::Failed(why) => Some(format!("Language server: {why}")),
    }
}

fn show_locations(
    editor: &mut EditorState,
    kind: NavKind,
    found: &[NavLocation],
) -> Option<String> {
    let entries: Vec<QuickfixEntry> = found
        .iter()
        .map(|l| QuickfixEntry {
            path: l.path.clone(),
            buffer_id: None,
            row: BufferRow(l.row),
            col: l.col,
            text: l.preview.clone(),
            severity: DiagSeverity::Info,
        })
        .collect();
    if let [only] = entries.as_slice() {
        return editor
            .jump_to_quickfix_entry(only)
            .err()
            .map(|e| e.to_string());
    }
    let count = entries.len();
    let list = editor.quickfix_mut();
    list.set_entries(entries);
    list.set_title(Some(kind.label().to_owned()));
    editor.open_quickfix_window(QfWindowKind::Quickfix);
    Some(format!("{count} {}", kind.label()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hover_drops_fences_and_wraps() {
        let md =
            "```rust\nfn main()\n```\n\n---\n\nShort docs.\n\n".to_owned() + &"word ".repeat(40);
        let lines = hover_lines(&md);
        assert_eq!(lines[0], "fn main()");
        assert_eq!(lines[1], "");
        assert!(lines[2].starts_with('─'));
        assert_eq!(lines[4], "Short docs.");
        assert!(lines.iter().all(|l| l.chars().count() <= HOVER_WIDTH));
        assert!(lines.len() > 6, "the long paragraph wrapped: {lines:?}");
    }

    #[test]
    fn long_hovers_are_cut() {
        let md = (0..100).map(|i| format!("line {i}\n")).collect::<String>();
        let lines = hover_lines(&md);
        assert_eq!(lines.len(), HOVER_LINES);
        assert_eq!(lines.last().unwrap(), "…");
    }

    #[test]
    fn the_keys_reach_their_commands() {
        use ruvi_modal::{DispatchOutcome, KeySequence, ModalEngine, ScopeContext};
        for (keys, want) in [
            ("K", NavKind::Hover),
            ("grd", NavKind::Definition),
            ("gd", NavKind::Definition),
            ("grD", NavKind::Declaration),
            ("gri", NavKind::Implementation),
            ("grt", NavKind::TypeDefinition),
            ("grr", NavKind::References),
        ] {
            let mut engine = ModalEngine::new();
            register_keymaps(engine.registry_mut());
            let mut editor = EditorState::new();
            let id = editor.open_text("fn a() {}\n", None);
            let ctx = ScopeContext::new(id);
            let mut got = None;
            for &kp in KeySequence::parse(keys).expect("keys").as_slice() {
                for action in engine.handle_key(kp, &ctx) {
                    if let Ok(DispatchOutcome::Custom(cmd)) =
                        engine.execute_action(action, &mut editor)
                    {
                        got = kind_of_command(cmd.as_str());
                    }
                }
            }
            assert_eq!(got, Some(want), "{keys}");
        }
    }

    #[test]
    fn commands_map_to_kinds() {
        assert_eq!(kind_of_command("lsp.references"), Some(NavKind::References));
        assert_eq!(kind_of_command("picker.files"), None);
    }
}
