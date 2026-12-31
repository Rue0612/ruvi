//! Shows the answers to `K` (hover) and the "go to" keys (`grd`, `grr`, ...).
//!
//! The servers are asked on the sync thread ([`LspSync::request`]); this
//! module turns what comes back into an editor action: a float for hover, a
//! jump for a single location, the quickfix list for several.
//!
//! [`LspSync::request`]: crate::lsp::sync::LspSync::request

use ruvi_core::coords::BufferRow;
use ruvi_core::editor::{DocLine, EditorState, QfWindowKind};
use ruvi_core::quickfix::{DiagSeverity, QuickfixEntry};
use ruvi_protocols::lsp::navigate::{NavKind, NavLocation, NavOutcome};

use super::doc_links::{LinkNames, without_addresses};

/// Widest hover line before it wraps.
const HOVER_WIDTH: usize = 76;

/// Tallest hover float, in lines.
const HOVER_LINES: usize = 30;

/// Starts and ends a block of code in Markdown.
const FENCE: &str = "```";

/// Said when the config turns the language servers off.
pub(crate) const TURNED_OFF: &str = "Language servers are turned off (lsp = false)";

/// The key commands this module answers (their keys are in [`crate::keymaps`]).
const COMMANDS: [(&str, NavKind); 7] = [
    ("lsp.hover", NavKind::Hover),
    ("lsp.signature_help", NavKind::SignatureHelp),
    ("lsp.definition", NavKind::Definition),
    ("lsp.declaration", NavKind::Declaration),
    ("lsp.implementation", NavKind::Implementation),
    ("lsp.type_definition", NavKind::TypeDefinition),
    ("lsp.references", NavKind::References),
];

/// The request a custom command id stands for, if it is one of ours.
#[must_use]
pub fn kind_of_command(command: &str) -> Option<NavKind> {
    COMMANDS
        .iter()
        .find(|(id, _)| *id == command)
        .map(|(_, kind)| *kind)
}

/// Hover Markdown as float lines: code fences are dropped and mark their
/// lines as code, rules become a line of dashes, links are their text alone
/// and long lines wrap at word boundaries.
#[must_use]
pub fn hover_lines(markdown: &str) -> Vec<DocLine> {
    let names = link_names(markdown);
    let mut out = Vec::new();
    // Lines of prose in a row: a link may start in one and end in the next.
    let mut paragraph = String::new();
    // The language of the fence the line is in.
    let mut fence: Option<String> = None;
    for line in markdown.lines() {
        let trimmed = line.trim_end();
        if let Some(tag) = trimmed.trim_start().strip_prefix(FENCE) {
            end_paragraph(&mut paragraph, &names, &mut out);
            fence = match fence {
                Some(_) => None,
                None => Some(language_of(tag)),
            };
            continue;
        }
        if fence.is_some() {
            out.push(DocLine {
                text: trimmed.to_owned(),
                code: fence.clone(),
                current: None,
            });
        } else if matches!(trimmed.trim(), "---" | "***" | "___") {
            end_paragraph(&mut paragraph, &names, &mut out);
            out.push(prose("─".repeat(HOVER_WIDTH.min(20))));
        } else if trimmed.is_empty() {
            end_paragraph(&mut paragraph, &names, &mut out);
            out.push(prose(String::new()));
        } else if !LinkNames::default().take(trimmed) {
            paragraph.push_str(trimmed);
            paragraph.push('\n');
        }
    }
    end_paragraph(&mut paragraph, &names, &mut out);
    let blank = |line: &DocLine| line.text.is_empty();
    while out.first().is_some_and(blank) {
        out.remove(0);
    }
    while out.last().is_some_and(blank) {
        out.pop();
    }
    // Two blank lines in a row add nothing.
    out.dedup_by(|a, b| blank(a) && blank(b));
    if out.len() > HOVER_LINES {
        out.truncate(HOVER_LINES - 1);
        out.push(prose("…".to_owned()));
    }
    out
}

/// The names the prose of `markdown` gives an address to.
fn link_names(markdown: &str) -> LinkNames {
    let mut names = LinkNames::default();
    let mut in_code = false;
    for line in markdown.lines() {
        if line.trim_start().starts_with(FENCE) {
            in_code = !in_code;
        } else if !in_code {
            names.take(line);
        }
    }
    names
}

/// Moves the lines of `paragraph` to `out`, wrapped.
fn end_paragraph(paragraph: &mut String, names: &LinkNames, out: &mut Vec<DocLine>) {
    for line in without_addresses(paragraph, names).lines() {
        wrap(line, out);
    }
    paragraph.clear();
}

/// The language a fence's tag names: `rust` of `rust,ignore`, and nothing for
/// a fence with no tag, which is taken for the file's.
fn language_of(tag: &str) -> String {
    let name = tag.trim().split([',', ' ', '{']).next().unwrap_or_default();
    name.to_ascii_lowercase()
}

const fn prose(text: String) -> DocLine {
    DocLine {
        text,
        code: None,
        current: None,
    }
}

fn wrap(line: &str, out: &mut Vec<DocLine>) {
    if line.chars().count() <= HOVER_WIDTH {
        out.push(prose(line.to_owned()));
        return;
    }
    let mut current = String::new();
    for word in line.split(' ') {
        let width = current.chars().count();
        if width > 0 && width + 1 + word.chars().count() > HOVER_WIDTH {
            out.push(prose(std::mem::take(&mut current)));
        }
        if !current.is_empty() {
            current.push(' ');
        }
        current.push_str(word);
    }
    out.push(prose(current));
}

/// Applies an answer to the editor. Returns the message to show, if any.
pub fn show(editor: &mut EditorState, kind: NavKind, outcome: NavOutcome) -> Option<String> {
    match outcome {
        NavOutcome::Hover(markdown) => {
            editor.open_doc_float(hover_lines(&markdown));
            None
        }
        NavOutcome::Signature(signature) => {
            editor.set_signature(Some(DocLine {
                text: signature.label,
                code: Some(String::new()),
                current: signature.current,
            }));
            None
        }
        NavOutcome::Locations(found) => show_locations(editor, kind, &found),
        // A list of the picker, not something of the editor.
        NavOutcome::Symbols(_) => None,
        // Lit where they are, by `word_uses`.
        NavOutcome::Uses(_) => None,
        NavOutcome::Nothing => Some(format!("No {} found", kind.label())),
        NavOutcome::Stale => Some(format!(
            "The language server was busy: ask for the {} again",
            kind.label()
        )),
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
            code: None,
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
        let found = hover_lines(&md);
        assert_eq!(found[0].code.as_deref(), Some("rust"));
        assert_eq!(found[4].code, None);
        let lines: Vec<&str> = found.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(lines[0], "fn main()");
        assert_eq!(lines[1], "");
        assert!(lines[2].starts_with('─'));
        assert_eq!(lines[4], "Short docs.");
        assert!(lines.iter().all(|l| l.chars().count() <= HOVER_WIDTH));
        assert!(lines.len() > 6, "the long paragraph wrapped: {lines:?}");
    }

    #[test]
    fn hover_links_are_their_text() {
        let md = "A [map] with [`Eq`](https://a.org/Eq) and the [module\nlevel](https://a.org).\n\n\
                  ```rust\nlet a = [b](c);\n[map]: x\n```\n\n[map]: https://a.org/map";
        let lines: Vec<String> = hover_lines(md).into_iter().map(|l| l.text).collect();
        assert_eq!(
            lines,
            [
                "A map with `Eq` and the module",
                "level.",
                "",
                "let a = [b](c);",
                "[map]: x",
            ]
        );
    }

    #[test]
    fn long_hovers_are_cut() {
        let md = (0..100).map(|i| format!("line {i}\n")).collect::<String>();
        let lines = hover_lines(&md);
        assert_eq!(lines.len(), HOVER_LINES);
        assert_eq!(lines.last().unwrap().text, "…");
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
            ("i<C-k>", NavKind::SignatureHelp),
        ] {
            let mut engine = ModalEngine::new();
            crate::keymaps::register_feature_defaults(
                engine.registry_mut(),
                crate::keymaps::Features {
                    file_tree: None,
                    terminal: false,
                },
            );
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
