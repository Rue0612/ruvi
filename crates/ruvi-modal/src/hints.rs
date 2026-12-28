//! Key hints for a which-key style popup: what can follow the keys typed so far.
//!
//! [`ModalEngine::key_hints`] describes the next keys for a pending prefix
//! (`<leader>`, `g`, `z`, `[`, `]`, `<C-w>`), an operator waiting for a motion
//! (`d`, `y`, `c`, ...), a text object (`di`, `va`), a register (`"`) or a mark
//! (`'`, `` ` ``). Bindings come from the [`crate::KeymapRegistry`] with their
//! descriptions; Vim's built-in commands come from the tables below.

use compact_str::CompactString;

use crate::grammar::{LiteralArg, PendingOperator};
use crate::scopes::{
    KeyCode, KeyContinuation, KeyModifiers, KeyPress, ScopeContext, hint_key_order,
};
use crate::{BufferId, ModalEngine, Mode, OperatorKind};

/// What a [`KeyHints`] list describes, so the popup can title it and fill in
/// lists that live in the editor (register and mark contents).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyHintKind {
    /// Keys that continue a pending prefix.
    Keys,
    /// Motions and text objects after an operator.
    Motions,
    /// Text objects after `i` / `a`.
    TextObjects,
    /// Register names after `"`; the host lists the registers' contents.
    Registers,
    /// Mark names after `'` or `` ` ``; the host lists the marks.
    Marks,
}

/// Hints for the keys typed so far.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyHints {
    /// The keys typed so far, in Vim notation (`<Space>`, `g`, `d`, `di`).
    pub prefix: String,
    /// What the hints describe.
    pub kind: KeyHintKind,
    /// The possible next keys, sorted.
    pub hints: Vec<KeyContinuation>,
    /// The key `<leader>` stands for, so a popup can write it that way.
    pub leader: KeyPress,
}

impl ModalEngine {
    /// Hints for what can follow the keys typed so far, or `None` when no
    /// multi-key command is in progress (single-key commands get no popup).
    #[must_use]
    pub fn key_hints(&self) -> Option<KeyHints> {
        self.key_hints_inner().map(|mut h| {
            h.leader = self.registry.leaders().leader;
            h
        })
    }

    fn key_hints_inner(&self) -> Option<KeyHints> {
        if self.pending_confirm.is_some() || self.pending_sub_confirm.is_some() {
            return None;
        }
        if let Some(lit) = self.grammar.literal_arg {
            return self.literal_hints(lit);
        }
        if !self.pending_keys.is_empty() {
            return self.prefix_hints();
        }
        if self.mode == Mode::OperatorPending {
            return Some(motion_hints(self.operator_prefix()));
        }
        None
    }

    /// Motions and text objects for charwise Visual mode. The host shows
    /// these right after `v` and hides them on the next key, like which-key.
    #[must_use]
    pub fn visual_motion_hints(&self) -> Option<KeyHints> {
        (self.mode == Mode::Visual(crate::VisualKind::Char)).then(|| motion_hints("v".to_owned()))
    }

    /// Turns key hints on or off. While on, a pending prefix that opens the
    /// hint popup waits for the next key instead of timing out, and `<BS>`
    /// steps back one key.
    pub const fn set_key_hints_enabled(&mut self, enabled: bool) {
        self.key_hints_enabled = enabled;
    }

    /// `true` while the pending keys open the hint popup and cannot run
    /// anything on their own, so `timeoutlen` does not apply.
    pub(crate) fn holds_pending_prefix(&self) -> bool {
        if !self.key_hints_enabled || !self.is_trigger() {
            return false;
        }
        let ctx = self.hint_scope();
        let scopes = ctx.scopes_in_order(self.mode);
        self.registry
            .resolve_exact(&scopes, self.pending_keys.as_slice())
            .is_none()
    }

    /// [`is_hint_trigger`], plus the configured leader key.
    fn is_trigger(&self) -> bool {
        let seq = self.pending_keys.as_slice();
        is_hint_trigger(seq) || seq == [self.registry.leaders().leader]
    }

    fn hint_scope(&self) -> ScopeContext {
        self.last_scope_ctx
            .clone()
            .unwrap_or_else(|| ScopeContext::new(BufferId(1)))
    }

    fn prefix_hints(&self) -> Option<KeyHints> {
        if !self.is_trigger() {
            return None;
        }
        let ctx = self.hint_scope();
        let scopes = ctx.scopes_in_order(self.mode);
        let seq = self.pending_keys.as_slice();
        let mut hints = self.registry.continuations(&scopes, seq);
        let normal_or_visual = matches!(self.mode, Mode::Normal | Mode::Visual(_));
        let table: &[(&str, &str)] = match seq {
            [k] if *k == KeyPress::char('g') => {
                if self.mode == Mode::Normal {
                    G_NORMAL
                } else if normal_or_visual {
                    G_VISUAL
                } else {
                    G_MOTIONS
                }
            }
            [k] if *k == KeyPress::char('z') && normal_or_visual => Z_KEYS,
            [k] if *k == KeyPress::char(']') && normal_or_visual => NEXT_KEYS,
            [k] if *k == KeyPress::char('[') && normal_or_visual => PREV_KEYS,
            [k] if *k == KeyPress::ctrl('w') && normal_or_visual => WINDOW_KEYS,
            _ => &[],
        };
        for &(key, desc) in table {
            let c = builtin(key, desc, false);
            // User bindings override the built-in command on the same key.
            if !hints.iter().any(|h| h.key == c.key) {
                hints.push(c);
            }
        }
        if hints.is_empty() {
            return None;
        }
        sort(&mut hints);
        let mut prefix = self.operator_prefix();
        prefix.push_str(&self.pending_keys.to_notation());
        Some(KeyHints {
            prefix,
            kind: KeyHintKind::Keys,
            hints,
            leader: KeyPress::char(' '),
        })
    }

    fn literal_hints(&self, lit: LiteralArg) -> Option<KeyHints> {
        let (kind, typed, table): (KeyHintKind, &str, &[(&str, &str)]) = match lit {
            LiteralArg::TextObject { inner } if self.grammar.ai_textobjects => {
                let typed = if inner { "i" } else { "a" };
                (KeyHintKind::TextObjects, typed, AI_TEXT_OBJECTS)
            }
            LiteralArg::TextObject { inner } => {
                let typed = if inner { "i" } else { "a" };
                (KeyHintKind::TextObjects, typed, TEXT_OBJECTS)
            }
            LiteralArg::AiTextObject { inner, search } => {
                let typed = match (inner, search) {
                    (true, crate::AiSearch::Prev) => "il",
                    (false, crate::AiSearch::Prev) => "al",
                    (true, _) => "in",
                    (false, _) => "an",
                };
                (
                    KeyHintKind::TextObjects,
                    typed,
                    &AI_TEXT_OBJECTS[..AI_TEXT_OBJECTS.len() - 2],
                )
            }
            LiteralArg::AiGoto { right } => (
                KeyHintKind::TextObjects,
                if right { "g]" } else { "g[" },
                &AI_TEXT_OBJECTS[..AI_TEXT_OBJECTS.len() - 2],
            ),
            LiteralArg::Register => (KeyHintKind::Registers, "\"", &[]),
            LiteralArg::JumpMark { linewise } => {
                (KeyHintKind::Marks, if linewise { "'" } else { "`" }, &[])
            }
            LiteralArg::SurroundAddChar
            | LiteralArg::SurroundDelete { .. }
            | LiteralArg::SurroundReplaceInput { .. }
            | LiteralArg::SurroundReplaceOutput { .. }
            | LiteralArg::SetMark
            | LiteralArg::FindChar(_)
            | LiteralArg::ReplaceChar
            | LiteralArg::RecordMacro
            | LiteralArg::PlayMacro => return None,
        };
        let mut hints: Vec<KeyContinuation> =
            table.iter().map(|&(k, d)| builtin(k, d, false)).collect();
        sort(&mut hints);
        let mut prefix = self.operator_prefix();
        prefix.push_str(typed);
        Some(KeyHints {
            prefix,
            kind,
            hints,
            leader: KeyPress::char(' '),
        })
    }

    /// The operator waiting for a motion, as typed (`d`, `gu`), else empty.
    fn operator_prefix(&self) -> String {
        if self.mode != Mode::OperatorPending {
            return String::new();
        }
        match self.grammar.pending_op {
            Some(PendingOperator::Builtin(OperatorKind::Delete)) => "d",
            Some(PendingOperator::Builtin(OperatorKind::Change)) => "c",
            Some(PendingOperator::Builtin(OperatorKind::Yank)) => "y",
            Some(PendingOperator::Builtin(OperatorKind::Indent)) => ">",
            Some(PendingOperator::Builtin(OperatorKind::Dedent)) => "<lt>",
            Some(PendingOperator::SurroundAdd) | None => "",
        }
        .to_owned()
    }
}

/// which-key's trigger rule: a single lowercase letter opens hints only for
/// `g` / `z`, a single uppercase letter only for `Z`; any other key (`<Space>`,
/// `[`, `]`, `<C-w>`, ...) and every multi-key prefix does.
#[must_use]
pub fn is_hint_trigger(seq: &[KeyPress]) -> bool {
    match seq {
        [] => false,
        [key] => match key.code {
            KeyCode::Char(ch)
                if key.modifiers.is_empty() || key.modifiers == KeyModifiers::SHIFT =>
            {
                if ch.is_ascii_lowercase() {
                    matches!(ch, 'g' | 'z')
                } else if ch.is_ascii_uppercase() {
                    ch == 'Z'
                } else {
                    true
                }
            }
            _ => true,
        },
        _ => true,
    }
}

fn motion_hints(prefix: String) -> KeyHints {
    let mut hints: Vec<KeyContinuation> =
        MOTIONS.iter().map(|&(k, d)| builtin(k, d, false)).collect();
    hints.push(builtin("i", "inside", true));
    hints.push(builtin("a", "around", true));
    hints.push(builtin("g", "motions", true));
    sort(&mut hints);
    KeyHints {
        prefix,
        kind: KeyHintKind::Motions,
        hints,
        leader: KeyPress::char(' '),
    }
}

fn builtin(key: &str, desc: &str, group: bool) -> KeyContinuation {
    let key = crate::KeySequence::parse(key)
        .ok()
        .and_then(|s| s.as_slice().first().copied())
        .unwrap_or_else(|| KeyPress::char('?'));
    KeyContinuation {
        key,
        description: CompactString::from(desc),
        group,
    }
}

/// which-key's order: groups last, letters and digits before symbols,
/// modifier keys last.
pub(crate) fn sort(hints: &mut [KeyContinuation]) {
    hints.sort_by_key(|h| (h.group, hint_key_order(h.key)));
}

/// Motions after an operator (`d`, `c`, `y`, ...).
const MOTIONS: &[(&str, &str)] = &[
    ("h", "Left"),
    ("j", "Down"),
    ("k", "Up"),
    ("l", "Right"),
    ("w", "Next word"),
    ("W", "Next WORD"),
    ("b", "Previous word"),
    ("B", "Previous WORD"),
    ("e", "Next end of word"),
    ("E", "Next end of WORD"),
    ("0", "Start of line"),
    ("^", "First non-blank character"),
    ("$", "End of line"),
    ("_", "Current line"),
    ("+", "First character of next line"),
    ("-", "First character of previous line"),
    ("|", "Screen column"),
    ("G", "Last line"),
    ("%", "Matching bracket"),
    ("{", "Previous empty line"),
    ("}", "Next empty line"),
    ("(", "Previous sentence"),
    (")", "Next sentence"),
    ("f", "Move to next char"),
    ("F", "Move to previous char"),
    ("t", "Move before next char"),
    ("T", "Move before previous char"),
    (";", "Next ftFT"),
    (",", "Previous ftFT"),
    ("H", "Top of screen"),
    ("M", "Middle of screen"),
    ("L", "Bottom of screen"),
    ("/", "Search forward"),
    ("?", "Search backward"),
    ("n", "Next search result"),
    ("N", "Previous search result"),
];

/// Text objects after `i` / `a`.
const TEXT_OBJECTS: &[(&str, &str)] = &[
    ("w", "word"),
    ("W", "WORD"),
    ("s", "sentence"),
    ("p", "paragraph"),
    ("b", "[(]) block"),
    ("(", "[(]) block"),
    (")", "[(]) block"),
    ("B", "[{}] block"),
    ("{", "[{}] block"),
    ("}", "[{}] block"),
    ("[", "[] block"),
    ("]", "[] block"),
    ("<lt>", "<> block"),
    (">", "<> block"),
    ("\"", "\" string"),
    ("'", "' string"),
    ("`", "` string"),
];

/// Text objects after `i` / `a` with `mini.ai` on (last two: `n`, `l`).
const AI_TEXT_OBJECTS: &[(&str, &str)] = &[
    ("w", "word"),
    ("W", "WORD"),
    ("s", "sentence"),
    ("p", "paragraph"),
    ("b", ")]} block"),
    ("(", "[(]) block"),
    (")", "[(]) block with whitespace"),
    ("B", "[{}] block"),
    ("{", "[{}] block"),
    ("}", "[{}] block with whitespace"),
    ("[", "[] block"),
    ("]", "[] block with whitespace"),
    ("<lt>", "<> block"),
    (">", "<> block with whitespace"),
    ("\"", "\" string"),
    ("'", "' string"),
    ("`", "` string"),
    ("q", "quote `\"'"),
    ("a", "argument"),
    ("f", "function call"),
    ("t", "tag"),
    ("_", "between _ (any punctuation)"),
    ("n", "next textobject"),
    ("l", "last textobject"),
];

/// `g` motions usable after an operator.
const G_MOTIONS: &[(&str, &str)] = &[
    ("g", "First line"),
    ("j", "Down (screen line)"),
    ("k", "Up (screen line)"),
    ("0", "Start of screen line"),
    ("^", "First non-blank of screen line"),
    ("$", "End of screen line"),
    ("_", "Last non-blank character"),
    ("e", "Previous end of word"),
    ("E", "Previous end of WORD"),
];

const G_VISUAL: &[(&str, &str)] = &[
    ("g", "First line"),
    ("j", "Down (screen line)"),
    ("k", "Up (screen line)"),
    ("0", "Start of screen line"),
    ("^", "First non-blank of screen line"),
    ("$", "End of screen line"),
    ("_", "Last non-blank character"),
    ("e", "Previous end of word"),
    ("E", "Previous end of WORD"),
    ("t", "Next tab"),
    ("T", "Previous tab"),
];

const G_NORMAL: &[(&str, &str)] = &[
    ("g", "First line"),
    ("j", "Down (screen line)"),
    ("k", "Up (screen line)"),
    ("0", "Start of screen line"),
    ("^", "First non-blank of screen line"),
    ("$", "End of screen line"),
    ("_", "Last non-blank character"),
    ("e", "Previous end of word"),
    ("E", "Previous end of WORD"),
    ("t", "Next tab"),
    ("T", "Previous tab"),
    ("J", "Join lines without spaces"),
    ("v", "Last visual selection"),
    (";", "Older change"),
    (",", "Newer change"),
];

const Z_KEYS: &[(&str, &str)] = &[
    ("z", "Center this line"),
    ("t", "Top this line"),
    ("b", "Bottom this line"),
    ("a", "Toggle fold under cursor"),
    ("c", "Close fold under cursor"),
    ("o", "Open fold under cursor"),
    ("M", "Close all folds"),
    ("R", "Open all folds"),
];

const NEXT_KEYS: &[(&str, &str)] = &[("c", "Next change"), ("d", "Next diagnostic")];

const PREV_KEYS: &[(&str, &str)] = &[("c", "Previous change"), ("d", "Previous diagnostic")];

const WINDOW_KEYS: &[(&str, &str)] = &[
    ("c", "Close window"),
    ("q", "Quit a window"),
    ("o", "Close all other windows"),
    ("h", "Go to the left window"),
    ("j", "Go to the down window"),
    ("k", "Go to the up window"),
    ("l", "Go to the right window"),
    ("w", "Switch windows"),
    ("W", "Switch windows backwards"),
    ("=", "Equally high and wide"),
    ("<lt>", "Decrease width"),
    (">", "Increase width"),
    ("+", "Increase height"),
    ("-", "Decrease height"),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Action, KeyScope, KeySequence};

    fn press(engine: &mut ModalEngine, notation: &str) -> Vec<Action> {
        let ctx = ScopeContext::new(BufferId(1));
        let mut out = Vec::new();
        for &key in KeySequence::parse(notation).unwrap().as_slice() {
            out.extend(engine.handle_key(key, &ctx));
        }
        out
    }

    fn keys(hints: &KeyHints) -> Vec<(String, String, bool)> {
        hints
            .hints
            .iter()
            .map(|h| (h.key.to_notation(), h.description.to_string(), h.group))
            .collect()
    }

    fn engine() -> ModalEngine {
        let mut engine = ModalEngine::new();
        engine.set_key_hints_enabled(true);
        engine
    }

    #[test]
    fn leader_lists_bindings_then_groups_and_waits() {
        let mut engine = engine();
        assert!(engine.key_hints().is_none());
        press(&mut engine, "<leader>");
        let hints = engine.key_hints().unwrap();
        assert_eq!(hints.prefix, "<Space>");
        assert_eq!(
            keys(&hints),
            vec![
                ("k".into(), "[K]eep this tab".into(), false),
                ("O".into(), "Open all folds".into(), false),
                ("q".into(), "Open diagnostic [Q]uickfix list".into(), false),
                ("z".into(), "Toggle [Z]fold".into(), false),
                ("Z".into(), "Close all folds".into(), false),
                ("u".into(), "[U]I toggle".into(), true),
            ]
        );
        // The popup holds the prefix: no timeout, so `<Space>` never runs as a motion.
        assert_eq!(engine.pending_timeout(), None);
        press(&mut engine, "u");
        let hints = engine.key_hints().unwrap();
        assert_eq!(hints.prefix, "<Space>u");
        assert_eq!(
            keys(&hints),
            vec![("w".into(), "Toggle line wrap".into(), false)]
        );

        // `<BS>` steps back one level, `<Esc>` closes.
        press(&mut engine, "<BS>");
        assert_eq!(engine.key_hints().unwrap().prefix, "<Space>");
        press(&mut engine, "<Esc>");
        assert!(engine.key_hints().is_none());
        assert!(engine.pending_keys().is_empty());
    }

    #[test]
    fn without_hints_the_prefix_still_times_out() {
        let mut engine = ModalEngine::new();
        press(&mut engine, "<leader>");
        assert!(engine.pending_timeout().is_some());
    }

    #[test]
    fn builtin_prefixes_have_vim_descriptions() {
        let mut engine = engine();
        press(&mut engine, "z");
        let z = keys(&engine.key_hints().unwrap());
        assert!(
            z.contains(&("a".into(), "Toggle fold under cursor".into(), false)),
            "{z:?}"
        );
        press(&mut engine, "<Esc>");
        press(&mut engine, "g");
        let g = keys(&engine.key_hints().unwrap());
        assert!(
            g.contains(&("g".into(), "First line".into(), false)),
            "{g:?}"
        );
        press(&mut engine, "<Esc>");
        press(&mut engine, "<C-w>");
        let w = keys(&engine.key_hints().unwrap());
        assert!(
            w.contains(&("c".into(), "Close window".into(), false)),
            "{w:?}"
        );
    }

    #[test]
    fn single_letters_other_than_g_z_never_trigger() {
        let mut engine = engine();
        engine
            .registry
            .bind_notation(
                KeyScope::Global(Mode::Normal),
                "sa",
                Action::ToggleWrap,
                "Add surrounding",
            )
            .unwrap();
        press(&mut engine, "s");
        assert!(engine.key_hints().is_none());
        assert!(engine.pending_timeout().is_some());
        assert!(is_hint_trigger(&KeySequence::parse("Z").unwrap().0));
        assert!(!is_hint_trigger(&KeySequence::parse("Q").unwrap().0));
        assert!(is_hint_trigger(&KeySequence::parse("\"").unwrap().0));
        assert!(is_hint_trigger(&KeySequence::parse("gr").unwrap().0));
    }

    #[test]
    fn operators_show_motions_then_text_objects() {
        let mut engine = engine();
        press(&mut engine, "d");
        let hints = engine.key_hints().unwrap();
        assert_eq!(
            (hints.prefix.as_str(), hints.kind),
            ("d", KeyHintKind::Motions)
        );
        let list = keys(&hints);
        assert!(list.contains(&("w".into(), "Next word".into(), false)));
        // Groups come last.
        assert!(list.last().unwrap().2, "{list:?}");
        press(&mut engine, "i");
        let hints = engine.key_hints().unwrap();
        assert_eq!(
            (hints.prefix.as_str(), hints.kind),
            ("di", KeyHintKind::TextObjects)
        );
        assert!(keys(&hints).contains(&("w".into(), "word".into(), false)));
        press(&mut engine, "w");
        assert!(engine.key_hints().is_none());
    }

    #[test]
    fn registers_marks_and_visual() {
        let mut engine = engine();
        press(&mut engine, "\"");
        assert_eq!(engine.key_hints().unwrap().kind, KeyHintKind::Registers);
        press(&mut engine, "<Esc>");
        press(&mut engine, "'");
        assert_eq!(engine.key_hints().unwrap().kind, KeyHintKind::Marks);
        press(&mut engine, "<Esc>");
        assert!(engine.visual_motion_hints().is_none());
        // `v` only switches mode once the host executes its action.
        engine.mode = Mode::Visual(crate::VisualKind::Char);
        assert_eq!(engine.visual_motion_hints().unwrap().prefix, "v");
    }
}
