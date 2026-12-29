//! What the key hints list: the typed keys, the key labels, and register and
//! mark contents.

use ruvi_core::editor::EditorState;
use ruvi_core::registers::RegisterName;
use ruvi_modal::{KeyCode, KeyHintKind, KeyModifiers, KeyPress, KeySequence};

/// Registers in which-key's order; empty ones are skipped.
const REGISTERS: &str = "*+\"-:.%/#0123456789abcdefghijklmnopqrstuvwxyz";
/// Buffer-local marks shown on `'` / `` ` ``.
const LOCAL_MARKS: &str = "abcdefghijklmnopqrstuvwxyz'`.[]<>";

/// One drawn entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Entry {
    pub(super) key: String,
    pub(super) desc: String,
    pub(super) group: bool,
    /// Register / mark contents are drawn in the separator color.
    pub(super) value: bool,
}

/// What the typed keys are waiting for, such as `Delete inside`, or nothing
/// for a prefix that has no name (`<leader>`, `g`).
pub(super) fn title(kind: KeyHintKind, prefix: &str) -> &'static str {
    match kind {
        KeyHintKind::Registers => "Registers",
        KeyHintKind::Marks => "Marks",
        KeyHintKind::Keys => "",
        KeyHintKind::Motions | KeyHintKind::TextObjects => match prefix {
            "d" => "Delete",
            "c" => "Change",
            "y" => "Yank",
            "v" => "Select",
            "di" => "Delete inside",
            "da" => "Delete around",
            "ci" => "Change inside",
            "ca" => "Change around",
            "yi" => "Yank inside",
            "ya" => "Yank around",
            "i" => "Select inside",
            "a" => "Select around",
            _ => "",
        },
    }
}

/// The typed keys as written on the panel: `<Space>u` → `<leader> u`.
pub(super) fn typed_keys(prefix: &str, leader: KeyPress) -> String {
    let Ok(seq) = KeySequence::parse(prefix) else {
        return prefix.to_owned();
    };
    let mut out = String::new();
    for (i, &key) in seq.as_slice().iter().enumerate() {
        if i == 0 && key == leader {
            out.push_str("<leader>");
            if seq.as_slice().len() > 1 {
                out.push(' ');
            }
        } else {
            out.push_str(&key.to_notation());
        }
    }
    out
}

/// How a key is drawn in the panel. With a Nerd Font, special keys become
/// glyphs like which-key's `icons.keys` (`<Space>` → `󱁐`, `<C-w>` → `󰘴 w`).
pub(super) fn key_label(key: KeyPress, have_nerd_font: bool) -> String {
    // `<` is one key, not the name Vim's notation gives it.
    if key == KeyPress::char('<') {
        return "<".to_owned();
    }
    if !have_nerd_font {
        return key.to_notation();
    }
    let mut out = String::new();
    if key.modifiers.ctrl {
        out.push_str("󰘴 ");
    }
    if key.modifiers.alt {
        out.push_str("󰘵 ");
    }
    let shifted_char = matches!(key.code, KeyCode::Char(_));
    if key.modifiers.shift && !shifted_char {
        out.push_str("󰘶 ");
    }
    match key.code {
        KeyCode::Char(' ') => out.push_str("󱁐 "),
        KeyCode::Char(ch) => out.push(ch),
        KeyCode::Enter => out.push_str("󰌑 "),
        KeyCode::Esc => out.push_str("󱊷 "),
        KeyCode::Tab => out.push_str("󰌒 "),
        KeyCode::Backspace => out.push_str("󰁮 "),
        _ => {
            // Arrows, F-keys and the rest keep Vim notation without modifiers.
            let plain = KeyPress::new(key.code, KeyModifiers::NONE).to_notation();
            out.push_str(&plain);
        }
    }
    out.trim_end().to_owned()
}

/// Non-empty registers with their contents on one line.
pub(super) fn register_entries(editor: &EditorState) -> Vec<Entry> {
    let store = editor.registers();
    REGISTERS
        .chars()
        .filter_map(|ch| {
            let name = RegisterName::parse(ch)?;
            let text = store.get(name)?.text.clone();
            (!text.is_empty()).then(|| value_entry(ch, &text))
        })
        .collect()
}

/// Set marks in the active buffer (with their line) and global marks.
pub(super) fn mark_entries(editor: &EditorState) -> Vec<Entry> {
    let buffer = editor.active_buffer();
    let mut out: Vec<Entry> = LOCAL_MARKS
        .chars()
        .filter_map(|ch| {
            let point = buffer.mark(ch)?;
            let line = buffer
                .line(point.row)
                .map(|l| l.to_string())
                .unwrap_or_default();
            Some(value_entry(ch, line.trim()))
        })
        .collect();
    for (ch, mark) in editor.iter_global_marks() {
        let place = mark.path.as_ref().map_or_else(
            || format!("line {}", mark.row.0 + 1),
            |p| format!("{}:{}", p.display(), mark.row.0 + 1),
        );
        out.push(value_entry(ch, &place));
    }
    out
}

fn value_entry(name: char, text: &str) -> Entry {
    let one_line: String = text
        .trim_end_matches('\n')
        .chars()
        .map(|c| {
            if c == '\n' {
                '↵'
            } else if c.is_control() {
                ' '
            } else {
                c
            }
        })
        .collect();
    Entry {
        key: name.to_string(),
        desc: one_line,
        group: false,
        value: true,
    }
}
