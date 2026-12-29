//! Composable Vim grammar state machine, literal-argument substates, and dot-repeat.

use ruvi_core::registers::RegisterName;

use crate::actions::{
    Action, AiSearch, Direction, FindCharKind, InsertPos, ModalError, Mode, MotionKind,
    OperatorKind, OperatorTarget, TextObjectKind, TextObjectSpec, VisualKind,
};
use crate::edit_commands::EditCommand;
use crate::scopes::{KeyCode, KeyModifiers, KeyPress, KeyResolution, KeyScope, KeymapRegistry};
use crate::search::SearchDirection;
use ruvi_core::layout::SplitAxis;

/// Single-key literal-argument substate that bypasses `KeymapRegistry`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LiteralArg {
    FindChar(FindCharKind),
    ReplaceChar,
    SetMark,
    JumpMark {
        linewise: bool,
    },
    Register,
    RecordMacro,
    PlayMacro,
    TextObject {
        inner: bool,
    },
    /// `mini.ai` `an`/`in`/`al`/`il`: waits for the textobject id.
    AiTextObject {
        inner: bool,
        search: AiSearch,
    },
    /// `mini.surround` `sa`: waits for the surrounding char after the motion.
    SurroundAddChar,
    /// `mini.surround` `sd` (`sdn`/`sdl`): waits for the surrounding char.
    SurroundDelete {
        search: AiSearch,
    },
    /// `mini.surround` `sr`: waits for the surrounding to find.
    SurroundReplaceInput {
        search: AiSearch,
    },
    /// `mini.surround` `sr{old}`: waits for the new surrounding.
    SurroundReplaceOutput {
        search: AiSearch,
        input: char,
    },
    /// `mini.ai` `g[` / `g]`: waits for the textobject id.
    AiGoto {
        right: bool,
    },
}

/// Visual edit operation captured for dot-repeat (`.`).
#[derive(Clone, Debug)]
pub(crate) enum VisualRepeatOp {
    Delete,
    Indent(usize),
    Dedent(usize),
    Text(OperatorKind),
    AddToNumber {
        amount: i64,
        progressive: bool,
    },
    Join {
        preserve_spaces: bool,
    },
    ReplaceChar(char),
    Change {
        keys: Vec<KeyPress>,
    },
    BlockInsert {
        after: bool,
        want_eol: bool,
        keys: Vec<KeyPress>,
    },
    BlockChange {
        keys: Vec<KeyPress>,
    },
}

/// Repeatable edit captured for Normal-mode `.` (dot-repeat).
#[derive(Clone, Debug)]
pub(crate) enum RepeatableEdit {
    NormalOperator {
        op: OperatorKind,
        register: Option<RegisterName>,
        count: usize,
        target: OperatorTarget,
    },
    InsertSession {
        pos: InsertPos,
        count: usize,
        keys: Vec<KeyPress>,
    },
    ChangeTarget {
        register: Option<RegisterName>,
        count: usize,
        target: OperatorTarget,
        keys: Vec<KeyPress>,
    },
    SubstituteChars {
        register: Option<RegisterName>,
        count: usize,
        keys: Vec<KeyPress>,
    },
    SubstituteLines {
        register: Option<RegisterName>,
        count: usize,
        keys: Vec<KeyPress>,
    },
    ReplaceChar {
        ch: char,
        count: usize,
    },
    /// `mini.surround` `sa` / `sd` / `sr` (the action, replayed as is).
    Surround(Box<Action>),
    DeleteCharUnderCursor(usize),
    DeleteCharBeforeCursor(usize),
    Paste {
        register: Option<RegisterName>,
        after: bool,
        count: usize,
    },
    JoinLines {
        count: usize,
        preserve_spaces: bool,
    },
    ToggleCaseChar(usize),
    Command(EditCommand),
    VisualEdit {
        kind: VisualKind,
        row_span: usize,
        col_span: usize,
        op: VisualRepeatOp,
    },
}

/// Active Visual selection state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct VisualState {
    pub kind: VisualKind,
    pub anchor: ruvi_core::coords::CharIdx,
    pub block_want_eol: bool,
}

/// Previously exited Visual selection preserved for `gv`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LastVisualState {
    pub kind: VisualKind,
    pub anchor: ruvi_core::coords::CharIdx,
    pub cursor: ruvi_core::coords::CharIdx,
    pub block_want_eol: bool,
}

/// Active multi-row Block Insert/Append session (`<C-v>` + `I`/`A`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BlockInsertSession {
    pub min_row: usize,
    pub max_row: usize,
    pub min_dcol: usize,
    pub max_dcol: usize,
    pub after: bool,
    pub want_eol: bool,
    pub anchor_char_on_min_row: usize,
    pub is_change: bool,
    pub keys: Vec<KeyPress>,
}

/// Composable grammar parser state held inside [`crate::ModalEngine`].
#[derive(Clone, Debug, Default)]
pub(crate) struct GrammarState {
    pub literal_arg: Option<LiteralArg>,
    pub pending_op: Option<OperatorKind>,
    pub op_count: Option<usize>,
    pub pending_register: Option<RegisterName>,
    /// Count typed before `/` or `?` (`2/foo<CR>`), consumed when the search is submitted.
    /// Kept outside [`GrammarState::clear`] because it must survive Command mode.
    pub search_count: Option<usize>,
    /// `mini.ai` textobjects are on (see [`crate::ai`]).
    pub ai_textobjects: bool,
    /// `mini.surround` keys (`sa`, `sd`, `sr`) are on.
    pub surround: bool,
    /// What `sa` will surround once the surrounding char is typed.
    pub surround_add: Option<OperatorTarget>,
    /// Count typed before `sa` / `sd` / `sr`.
    pub surround_count: Option<usize>,
}

/// Operator hook id that marks a pending `sa` (`mini.surround` add).
pub(crate) const SURROUND_ADD_HOOK: &str = "ruvi.surround.add";

impl GrammarState {
    pub(crate) fn clear(&mut self) {
        self.literal_arg = None;
        self.pending_op = None;
        self.op_count = None;
        self.pending_register = None;
    }
}

pub(crate) fn count_digit_for(key: KeyPress, has_pending_count: bool) -> Option<usize> {
    if !key.modifiers.is_empty() {
        return None;
    }
    match key.code {
        KeyCode::Char(ch @ '1'..='9') => Some((ch as usize) - ('0' as usize)),
        KeyCode::Char('0') if has_pending_count => Some(0),
        _ => None,
    }
}

/// Keys that need another key. An operator waits for that one too, so that the
/// second key of `dz` or `d[` doesn't run by itself.
pub(crate) fn is_builtin_prefix(key: KeyPress, mode: Mode) -> bool {
    let normal = matches!(mode, Mode::Normal | Mode::Visual(_) | Mode::OperatorPending);
    let prefix = matches!(key.code, KeyCode::Char('g' | 'z' | 'Z' | ']' | '['));
    normal && (key == KeyPress::ctrl('w') || (prefix && key.modifiers.is_empty()))
}

pub(crate) fn parse_text_object_char(ch: char) -> Option<TextObjectKind> {
    match ch {
        'w' => Some(TextObjectKind::Word),
        'W' => Some(TextObjectKind::BigWord),
        'p' => Some(TextObjectKind::Paragraph),
        's' => Some(TextObjectKind::Sentence),
        '(' | ')' | 'b' => Some(TextObjectKind::Paren),
        '[' | ']' => Some(TextObjectKind::Bracket),
        '{' | '}' | 'B' => Some(TextObjectKind::Brace),
        '<' | '>' => Some(TextObjectKind::Angle),
        '"' => Some(TextObjectKind::DoubleQuote),
        '\'' => Some(TextObjectKind::SingleQuote),
        '`' => Some(TextObjectKind::Backtick),
        _ => None,
    }
}

pub(crate) fn operator_from_key(key: KeyPress) -> Option<OperatorKind> {
    if !key.modifiers.is_empty() {
        return None;
    }
    match key.code {
        KeyCode::Char('d') => Some(OperatorKind::Delete),
        KeyCode::Char('c') => Some(OperatorKind::Change),
        KeyCode::Char('y') => Some(OperatorKind::Yank),
        KeyCode::Char('>') => Some(OperatorKind::Indent),
        KeyCode::Char('<') => Some(OperatorKind::Dedent),
        _ => None,
    }
}

pub(crate) fn is_abort_key(key: KeyPress) -> bool {
    key.code == KeyCode::Esc
        || (key.modifiers == KeyModifiers::CTRL && key.code == KeyCode::Char('c'))
}

/// Resolves a literal-argument substate key press directly, bypassing `KeymapRegistry`.
#[expect(clippy::too_many_lines, reason = "legacy, see AGENTS.md rule 9")]
pub(crate) fn resolve_literal_arg(
    lit: LiteralArg,
    key: KeyPress,
    mode: &mut Mode,
    count: &mut Option<usize>,
    grammar: &mut GrammarState,
    status_message: &mut crate::messages::MessageLine,
) -> Vec<Action> {
    if is_abort_key(key) {
        let was_visual = mode.is_visual();
        grammar.clear();
        *count = None;
        if was_visual {
            *mode = Mode::Normal;
            return vec![Action::ExitVisual];
        }
        if *mode == Mode::OperatorPending {
            *mode = Mode::Normal;
        }
        return Vec::new();
    }

    let arg_char = match key.code {
        KeyCode::Char(ch) if !key.modifiers.ctrl && !key.modifiers.alt => Some(ch),
        KeyCode::Enter
            if lit == LiteralArg::ReplaceChar && !key.modifiers.ctrl && !key.modifiers.alt =>
        {
            Some('\n')
        }
        _ => None,
    };

    let Some(ch) = arg_char else {
        let was_visual = mode.is_visual();
        grammar.clear();
        *count = None;
        if *mode == Mode::OperatorPending {
            *mode = Mode::Normal;
        } else if was_visual {
            *mode = Mode::Normal;
            return vec![Action::ExitVisual];
        }
        return Vec::new();
    };

    grammar.literal_arg = None;

    match lit {
        LiteralArg::Register => {
            if let Some(reg) = RegisterName::parse(ch) {
                grammar.pending_register = Some(reg);
            } else {
                status_message.show(ModalError::InvalidRegister(ch).to_string());
                grammar.clear();
                *count = None;
                if *mode == Mode::OperatorPending {
                    *mode = Mode::Normal;
                }
            }
            Vec::new()
        }
        LiteralArg::RecordMacro => {
            *count = None;
            grammar.clear();
            vec![Action::StartMacroRecord(ch)]
        }
        LiteralArg::PlayMacro => {
            let n = count.take().unwrap_or(1).max(1);
            grammar.clear();
            vec![Action::PlayMacro {
                reg: Some(ch),
                count: n,
            }]
        }
        LiteralArg::SetMark => {
            *count = None;
            grammar.clear();
            vec![Action::SetMark(ch)]
        }
        LiteralArg::ReplaceChar => {
            let n = count.take().unwrap_or(1).max(1);
            grammar.clear();
            vec![Action::ReplaceChar { ch, count: n }]
        }
        LiteralArg::FindChar(kind) => {
            let motion = MotionKind::FindChar { kind, ch };
            emit_motion_or_operator(motion, None, mode, count, grammar)
        }
        LiteralArg::JumpMark { linewise } => {
            let motion = MotionKind::JumpMark { name: ch, linewise };
            emit_motion_or_operator(motion, None, mode, count, grammar)
        }
        LiteralArg::SurroundAddChar => {
            let target = grammar.surround_add.take();
            let n = grammar.surround_count.take().unwrap_or(1).max(1);
            *count = None;
            let was_visual = mode.is_visual();
            grammar.clear();
            let Some(target) = target else {
                return Vec::new();
            };
            if was_visual {
                *mode = Mode::Normal;
            }
            vec![Action::SurroundAdd {
                target,
                ch,
                count: n,
            }]
        }
        LiteralArg::SurroundDelete {
            search: AiSearch::Cover,
        } if matches!(ch, 'n' | 'l') => {
            let search = if ch == 'n' {
                AiSearch::Next
            } else {
                AiSearch::Prev
            };
            grammar.literal_arg = Some(LiteralArg::SurroundDelete { search });
            Vec::new()
        }
        LiteralArg::SurroundDelete { search } => {
            let n = grammar.surround_count.take().unwrap_or(1).max(1);
            *count = None;
            grammar.clear();
            vec![Action::SurroundDelete {
                ch,
                search,
                count: n,
            }]
        }
        LiteralArg::SurroundReplaceInput {
            search: AiSearch::Cover,
        } if matches!(ch, 'n' | 'l') => {
            let search = if ch == 'n' {
                AiSearch::Next
            } else {
                AiSearch::Prev
            };
            grammar.literal_arg = Some(LiteralArg::SurroundReplaceInput { search });
            Vec::new()
        }
        LiteralArg::SurroundReplaceInput { search } => {
            grammar.literal_arg = Some(LiteralArg::SurroundReplaceOutput { search, input: ch });
            Vec::new()
        }
        LiteralArg::SurroundReplaceOutput { search, input } => {
            let n = grammar.surround_count.take().unwrap_or(1).max(1);
            *count = None;
            grammar.clear();
            vec![Action::SurroundReplace {
                input,
                output: ch,
                search,
                count: n,
            }]
        }
        LiteralArg::AiGoto { right } => {
            let motion = MotionKind::AiEdge { right, id: ch };
            emit_motion_or_operator(motion, None, mode, count, grammar)
        }
        LiteralArg::TextObject { inner } if grammar.ai_textobjects && matches!(ch, 'n' | 'l') => {
            let search = if ch == 'n' {
                AiSearch::Next
            } else {
                AiSearch::Prev
            };
            grammar.literal_arg = Some(LiteralArg::AiTextObject { inner, search });
            Vec::new()
        }
        LiteralArg::TextObject { inner } | LiteralArg::AiTextObject { inner, .. } => {
            let search = match lit {
                LiteralArg::AiTextObject { search, .. } => search,
                _ => AiSearch::CoverOrNext,
            };
            let kind = if grammar.ai_textobjects && crate::ai::has_object(ch) {
                Some(TextObjectKind::Ai { id: ch, search })
            } else {
                parse_text_object_char(ch)
            };
            let Some(kind) = kind else {
                let was_op = *mode == Mode::OperatorPending;
                grammar.clear();
                *count = None;
                if was_op {
                    *mode = Mode::Normal;
                }
                return Vec::new();
            };
            let spec = TextObjectSpec { inner, kind };
            if let Some(op) = grammar.pending_op.take() {
                let op_c = grammar.op_count.take().unwrap_or(1);
                let mot_c = count.take().unwrap_or(1);
                let total = op_c.saturating_mul(mot_c).clamp(1, 1_000_000);
                let reg = grammar.pending_register.take();
                *mode = Mode::Normal;
                vec![Action::ApplyOperator {
                    op,
                    register: reg,
                    count: total,
                    target: OperatorTarget::TextObject { spec, count: total },
                }]
            } else if mode.is_visual() {
                let n = count.take().unwrap_or(1).max(1);
                vec![Action::SelectTextObject { spec, count: n }]
            } else {
                grammar.clear();
                *count = None;
                Vec::new()
            }
        }
    }
}

pub(crate) fn emit_motion_or_operator(
    motion: MotionKind,
    explicit_count: Option<usize>,
    mode: &mut Mode,
    count: &mut Option<usize>,
    grammar: &mut GrammarState,
) -> Vec<Action> {
    let raw_motion_count = explicit_count.or_else(|| count.take());
    if let Some(op) = grammar.pending_op.take() {
        let op_c = grammar.op_count.take();
        let reg = grammar.pending_register.take();
        *mode = Mode::Normal;
        let final_motion = match motion {
            MotionKind::BufferStart(_) => MotionKind::BufferStart(raw_motion_count.or(op_c)),
            MotionKind::BufferEnd(_) => MotionKind::BufferEnd(raw_motion_count.or(op_c)),
            other => other,
        };
        let total = op_c
            .unwrap_or(1)
            .saturating_mul(raw_motion_count.unwrap_or(1))
            .clamp(1, 1_000_000);
        return vec![Action::ApplyOperator {
            op,
            register: reg,
            count: total,
            target: OperatorTarget::Motion {
                motion: final_motion,
                count: total,
            },
        }];
    }

    grammar.pending_register = None;
    let n = raw_motion_count.unwrap_or(1).max(1);
    vec![motion_to_action(motion, raw_motion_count, n)]
}

fn motion_to_action(motion: MotionKind, raw_count: Option<usize>, n: usize) -> Action {
    match motion {
        MotionKind::Left => Action::MoveLeft(n),
        MotionKind::Down => Action::MoveDown(n),
        MotionKind::Up => Action::MoveUp(n),
        MotionKind::Right => Action::MoveRight(n),
        MotionKind::WordForward => Action::WordForward(n),
        MotionKind::WordBack => Action::WordBack(n),
        MotionKind::WordEnd => Action::WordEnd(n),
        MotionKind::LineStart => Action::LineStart,
        MotionKind::FirstNonBlank => Action::FirstNonBlank,
        MotionKind::LineEnd => Action::LineEnd(n),
        MotionKind::BufferStart(line) => Action::BufferStart(line.or(raw_count)),
        MotionKind::BufferEnd(line) => Action::BufferEnd(line.or(raw_count)),
        other => Action::Motion {
            kind: other,
            count: n,
        },
    }
}

pub(crate) fn builtin_motion_single_key(
    key: KeyPress,
    raw_count: Option<usize>,
) -> Option<MotionKind> {
    if !key.modifiers.is_empty() {
        return None;
    }
    match key.code {
        KeyCode::Char('h') | KeyCode::Left => Some(MotionKind::Left),
        KeyCode::Char('j') | KeyCode::Down => Some(MotionKind::Down),
        KeyCode::Char('k') | KeyCode::Up => Some(MotionKind::Up),
        KeyCode::Char('l') | KeyCode::Right => Some(MotionKind::Right),
        KeyCode::Char(' ') => Some(MotionKind::SpaceForward),
        KeyCode::Backspace => Some(MotionKind::BackspaceBackward),
        KeyCode::Char('w') => Some(MotionKind::WordForward),
        KeyCode::Char('b') => Some(MotionKind::WordBack),
        KeyCode::Char('e') => Some(MotionKind::WordEnd),
        KeyCode::Char('W') => Some(MotionKind::BigWordForward),
        KeyCode::Char('B') => Some(MotionKind::BigWordBack),
        KeyCode::Char('E') => Some(MotionKind::BigWordEnd),
        KeyCode::Char('0') | KeyCode::Home => Some(MotionKind::LineStart),
        KeyCode::Char('^') => Some(MotionKind::FirstNonBlank),
        KeyCode::Char('$') | KeyCode::End => Some(MotionKind::LineEnd),
        KeyCode::Char('|') => Some(MotionKind::ScreenCol),
        KeyCode::Char('+') | KeyCode::Enter => Some(MotionKind::FirstNonBlankDown),
        KeyCode::Char('-') => Some(MotionKind::FirstNonBlankUp),
        KeyCode::Char('_') => Some(MotionKind::FirstNonBlankLine),
        KeyCode::Char('G') => Some(MotionKind::BufferEnd(raw_count)),
        KeyCode::Char('%') => {
            if raw_count.is_some() {
                Some(MotionKind::PercentFile)
            } else {
                Some(MotionKind::MatchBracket)
            }
        }
        KeyCode::Char(';') => Some(MotionKind::RepeatFindChar { reverse: false }),
        KeyCode::Char(',') => Some(MotionKind::RepeatFindChar { reverse: true }),
        KeyCode::Char('}') => Some(MotionKind::ParagraphForward),
        KeyCode::Char('{') => Some(MotionKind::ParagraphBack),
        KeyCode::Char(')') => Some(MotionKind::SentenceForward),
        KeyCode::Char('(') => Some(MotionKind::SentenceBack),
        KeyCode::Char('H') => Some(MotionKind::WindowTop),
        KeyCode::Char('M') => Some(MotionKind::WindowMiddle),
        KeyCode::Char('L') => Some(MotionKind::WindowBottom),
        _ => None,
    }
}

#[expect(clippy::too_many_lines, reason = "legacy, see AGENTS.md rule 9")]
pub(crate) fn builtin_multi_key_sequence(
    seq: &[KeyPress],
    mode: &mut Mode,
    count: &mut Option<usize>,
    grammar: &mut GrammarState,
) -> Option<Vec<Action>> {
    // `mini.surround`: `sa`, `sd`, `sr` (`s` alone stays substitute)
    if grammar.surround
        && seq.len() == 2
        && seq[0] == KeyPress::char('s')
        && grammar.pending_op.is_none()
        && seq[1].modifiers.is_empty()
    {
        match (seq[1].code, *mode) {
            (KeyCode::Char('a'), Mode::Normal) => {
                grammar.surround_count = count.take();
                grammar.pending_op = Some(OperatorKind::Hook(crate::actions::OperatorHookId::new(
                    SURROUND_ADD_HOOK,
                )));
                grammar.op_count = None;
                *mode = Mode::OperatorPending;
                return Some(Vec::new());
            }
            (KeyCode::Char('a'), Mode::Visual(_)) => {
                grammar.surround_count = count.take();
                grammar.surround_add = Some(OperatorTarget::VisualSelection);
                grammar.literal_arg = Some(LiteralArg::SurroundAddChar);
                return Some(Vec::new());
            }
            (KeyCode::Char('d'), Mode::Normal) => {
                grammar.surround_count = count.take();
                grammar.literal_arg = Some(LiteralArg::SurroundDelete {
                    search: AiSearch::Cover,
                });
                return Some(Vec::new());
            }
            (KeyCode::Char('r'), Mode::Normal) => {
                grammar.surround_count = count.take();
                grammar.literal_arg = Some(LiteralArg::SurroundReplaceInput {
                    search: AiSearch::Cover,
                });
                return Some(Vec::new());
            }
            _ => {}
        }
    }

    // `g` prefix sequences
    if seq.len() == 2 && seq[0] == KeyPress::char('g') {
        let k2 = seq[1];
        if !k2.modifiers.is_empty() {
            return None;
        }
        let motion = match k2.code {
            KeyCode::Char('g') => Some(MotionKind::BufferStart(*count)),
            KeyCode::Char('j') => Some(MotionKind::VisualLineDown),
            KeyCode::Char('k') => Some(MotionKind::VisualLineUp),
            KeyCode::Char('0') => Some(MotionKind::VisualLineStart),
            KeyCode::Char('^') => Some(MotionKind::VisualFirstNonBlank),
            KeyCode::Char('$') => Some(MotionKind::VisualLineEnd),
            KeyCode::Char('_') => Some(MotionKind::LineLastNonBlank),
            KeyCode::Char('e') => Some(MotionKind::WordEndBack),
            KeyCode::Char('E') => Some(MotionKind::BigWordEndBack),
            KeyCode::Char(c @ ('[' | ']')) if grammar.ai_textobjects => {
                grammar.literal_arg = Some(LiteralArg::AiGoto { right: c == ']' });
                return Some(Vec::new());
            }
            _ => None,
        };
        if let Some(m) = motion {
            return Some(emit_motion_or_operator(m, None, mode, count, grammar));
        }

        if matches!(*mode, Mode::Normal | Mode::Visual(_)) {
            let tab_act = match k2.code {
                KeyCode::Char('t') => Some(Action::NextTab(count.take().unwrap_or(1).max(1))),
                KeyCode::Char('T') => Some(Action::PrevTab(count.take().unwrap_or(1).max(1))),
                _ => None,
            };
            if let Some(a) = tab_act {
                grammar.clear();
                return Some(vec![a]);
            }
        }

        if *mode == Mode::Normal {
            let act = match k2.code {
                KeyCode::Char('J') => Some(Action::JoinLines {
                    count: count.take().unwrap_or(1).max(1),
                    preserve_spaces: true,
                }),
                KeyCode::Char('v') => {
                    *count = None;
                    Some(Action::ReselectVisual)
                }
                KeyCode::Char(';') => {
                    Some(Action::ChangeListOlder(count.take().unwrap_or(1).max(1)))
                }
                KeyCode::Char(',') => {
                    Some(Action::ChangeListNewer(count.take().unwrap_or(1).max(1)))
                }
                _ => None,
            };
            if let Some(a) = act {
                grammar.clear();
                return Some(vec![a]);
            }
        }
        return None;
    }

    // `]` / `[` diff hunk sequences (Normal & Visual)
    if seq.len() == 2 && matches!(*mode, Mode::Normal | Mode::Visual(_)) {
        if seq == [KeyPress::char(']'), KeyPress::char('c')] {
            let n = count.take().unwrap_or(1).max(1);
            return Some(vec![Action::JumpDiffHunk {
                forward: true,
                count: n,
            }]);
        }
        if seq == [KeyPress::char('['), KeyPress::char('c')] {
            let n = count.take().unwrap_or(1).max(1);
            return Some(vec![Action::JumpDiffHunk {
                forward: false,
                count: n,
            }]);
        }
        if seq == [KeyPress::char(']'), KeyPress::char('d')] {
            let n = count.take().unwrap_or(1).max(1);
            return Some(vec![Action::JumpDiagnostic {
                forward: true,
                count: n,
            }]);
        }
        if seq == [KeyPress::char('['), KeyPress::char('d')] {
            let n = count.take().unwrap_or(1).max(1);
            return Some(vec![Action::JumpDiagnostic {
                forward: false,
                count: n,
            }]);
        }
    }

    // `z` viewport alignment sequences (Normal & Visual)
    if seq.len() == 2
        && seq[0] == KeyPress::char('z')
        && matches!(*mode, Mode::Normal | Mode::Visual(_))
    {
        let act = match seq[1] {
            k if k == KeyPress::char('z') => Some(Action::ScrollCursorCenter),
            k if k == KeyPress::char('t') => Some(Action::ScrollCursorTop),
            k if k == KeyPress::char('b') => Some(Action::ScrollCursorBottom),
            k if k == KeyPress::char('c') => Some(Action::FoldClose(count.unwrap_or(1))),
            k if k == KeyPress::char('o') => Some(Action::FoldOpen(count.unwrap_or(1))),
            k if k == KeyPress::char('a') => Some(Action::FoldToggle(count.unwrap_or(1))),
            k if k == KeyPress::char('R') => Some(Action::FoldOpenAll),
            k if k == KeyPress::char('M') => Some(Action::FoldCloseAll),
            _ => None,
        };
        if let Some(a) = act {
            *count = None;
            return Some(vec![a]);
        }
    }

    // `<C-w>` split/window commands
    if seq.len() == 2
        && seq[0] == KeyPress::ctrl('w')
        && matches!(*mode, Mode::Normal | Mode::Visual(_))
    {
        let n = count.take().unwrap_or(1).max(1);
        let k2 = seq[1];
        let act = match k2 {
            k if k == KeyPress::char('s') || k == KeyPress::ctrl('s') => {
                Some(Action::SplitWindow {
                    axis: SplitAxis::Horizontal,
                    path: None,
                })
            }
            k if k == KeyPress::char('v') || k == KeyPress::ctrl('v') => {
                Some(Action::SplitWindow {
                    axis: SplitAxis::Vertical,
                    path: None,
                })
            }
            k if k == KeyPress::char('c')
                || k == KeyPress::ctrl('c')
                || k == KeyPress::char('q')
                || k == KeyPress::ctrl('q') =>
            {
                Some(Action::CloseWindow)
            }
            k if k == KeyPress::char('o') || k == KeyPress::ctrl('o') => Some(Action::OnlyWindow),
            k if k == KeyPress::char('h')
                || k == KeyPress::ctrl('h')
                || k == KeyPress::new(KeyCode::Left, KeyModifiers::NONE) =>
            {
                Some(Action::FocusWindow(Direction::Left))
            }
            k if k == KeyPress::char('j')
                || k == KeyPress::ctrl('j')
                || k == KeyPress::new(KeyCode::Down, KeyModifiers::NONE) =>
            {
                Some(Action::FocusWindow(Direction::Down))
            }
            k if k == KeyPress::char('k')
                || k == KeyPress::ctrl('k')
                || k == KeyPress::new(KeyCode::Up, KeyModifiers::NONE) =>
            {
                Some(Action::FocusWindow(Direction::Up))
            }
            k if k == KeyPress::char('l')
                || k == KeyPress::ctrl('l')
                || k == KeyPress::new(KeyCode::Right, KeyModifiers::NONE) =>
            {
                Some(Action::FocusWindow(Direction::Right))
            }
            k if k == KeyPress::char('w') || k == KeyPress::ctrl('w') => {
                Some(Action::CycleWindow {
                    forward: true,
                    count: n,
                })
            }
            k if k == KeyPress::char('W') => Some(Action::CycleWindow {
                forward: false,
                count: n,
            }),
            k if k == KeyPress::char('d') => Some(Action::OpenDiagnosticFloat),
            k if k == KeyPress::char('=') => Some(Action::EqualizeWindows),
            k if k == KeyPress::char('<') => Some(Action::ResizeWindow {
                axis: SplitAxis::Vertical,
                delta_permille: -(50i16
                    .saturating_mul(i16::try_from(n.min(20)).unwrap_or(i16::MAX))),
            }),
            k if k == KeyPress::char('>') => Some(Action::ResizeWindow {
                axis: SplitAxis::Vertical,
                delta_permille: 50i16.saturating_mul(i16::try_from(n.min(20)).unwrap_or(i16::MAX)),
            }),
            k if k == KeyPress::char('+') => Some(Action::ResizeWindow {
                axis: SplitAxis::Horizontal,
                delta_permille: 50i16.saturating_mul(i16::try_from(n.min(20)).unwrap_or(i16::MAX)),
            }),
            k if k == KeyPress::char('-') => Some(Action::ResizeWindow {
                axis: SplitAxis::Horizontal,
                delta_permille: -(50i16
                    .saturating_mul(i16::try_from(n.min(20)).unwrap_or(i16::MAX))),
            }),
            _ => None,
        };
        if let Some(a) = act {
            grammar.clear();
            return Some(vec![a]);
        }
    }

    None
}

#[expect(clippy::too_many_lines, reason = "legacy, see AGENTS.md rule 9")]
pub(crate) fn builtin_normal_single_key_or_substate(
    key: KeyPress,
    mode: &mut Mode,
    count: &mut Option<usize>,
    grammar: &mut GrammarState,
    is_recording_macro: bool,
) -> Vec<Action> {
    // 1. Visual-mode-specific commands
    if let Mode::Visual(vkind) = *mode {
        if is_abort_key(key) {
            grammar.clear();
            *count = None;
            return vec![Action::ExitVisual];
        }
        if key.modifiers.is_empty() {
            match key.code {
                KeyCode::Char('v') => {
                    *count = None;
                    return vec![Action::EnterVisual(VisualKind::Char)];
                }
                KeyCode::Char('V') => {
                    *count = None;
                    return vec![Action::EnterVisual(VisualKind::Line)];
                }
                KeyCode::Char('o') => {
                    *count = None;
                    return vec![Action::VisualSwapEnd {
                        horizontal_only_in_block: false,
                    }];
                }
                KeyCode::Char('O') => {
                    *count = None;
                    return vec![Action::VisualSwapEnd {
                        horizontal_only_in_block: true,
                    }];
                }
                KeyCode::Char('i') => {
                    grammar.literal_arg = Some(LiteralArg::TextObject { inner: true });
                    return Vec::new();
                }
                KeyCode::Char('a') => {
                    grammar.literal_arg = Some(LiteralArg::TextObject { inner: false });
                    return Vec::new();
                }
                KeyCode::Char('I') if vkind == VisualKind::Block => {
                    *count = None;
                    return vec![Action::VisualBlockInsert { after: false }];
                }
                KeyCode::Char('A') if vkind == VisualKind::Block => {
                    *count = None;
                    return vec![Action::VisualBlockInsert { after: true }];
                }
                KeyCode::Char('r') => {
                    grammar.literal_arg = Some(LiteralArg::ReplaceChar);
                    return Vec::new();
                }
                KeyCode::Char('"') => {
                    grammar.literal_arg = Some(LiteralArg::Register);
                    return Vec::new();
                }
                KeyCode::Char('d' | 'x') => {
                    let reg = grammar.pending_register.take();
                    *count = None;
                    return vec![Action::ApplyOperator {
                        op: OperatorKind::Delete,
                        register: reg,
                        count: 1,
                        target: OperatorTarget::VisualSelection,
                    }];
                }
                KeyCode::Char('c' | 's') => {
                    let reg = grammar.pending_register.take();
                    *count = None;
                    return vec![Action::ApplyOperator {
                        op: OperatorKind::Change,
                        register: reg,
                        count: 1,
                        target: OperatorTarget::VisualSelection,
                    }];
                }
                KeyCode::Char('y') => {
                    let reg = grammar.pending_register.take();
                    *count = None;
                    return vec![Action::ApplyOperator {
                        op: OperatorKind::Yank,
                        register: reg,
                        count: 1,
                        target: OperatorTarget::VisualSelection,
                    }];
                }
                KeyCode::Char('Y') => {
                    let reg = grammar.pending_register.take();
                    *count = None;
                    let op_act = Action::ApplyOperator {
                        op: OperatorKind::Yank,
                        register: reg,
                        count: 1,
                        target: OperatorTarget::VisualSelection,
                    };
                    if vkind == VisualKind::Line {
                        return vec![op_act];
                    }
                    return vec![Action::EnterVisual(VisualKind::Line), op_act];
                }
                KeyCode::Char('S') => {
                    let reg = grammar.pending_register.take();
                    *count = None;
                    let op_act = Action::ApplyOperator {
                        op: OperatorKind::Change,
                        register: reg,
                        count: 1,
                        target: OperatorTarget::VisualSelection,
                    };
                    if vkind == VisualKind::Line {
                        return vec![op_act];
                    }
                    return vec![Action::EnterVisual(VisualKind::Line), op_act];
                }
                KeyCode::Char('>') => {
                    let n = count.take().unwrap_or(1).max(1);
                    return vec![Action::ApplyOperator {
                        op: OperatorKind::Indent,
                        register: None,
                        count: n,
                        target: OperatorTarget::VisualSelection,
                    }];
                }
                KeyCode::Char('<') => {
                    let n = count.take().unwrap_or(1).max(1);
                    return vec![Action::ApplyOperator {
                        op: OperatorKind::Dedent,
                        register: None,
                        count: n,
                        target: OperatorTarget::VisualSelection,
                    }];
                }
                KeyCode::Char('~') => {
                    *count = None;
                    return vec![Action::ToggleCaseChar(1)];
                }
                KeyCode::Char('J') => {
                    *count = None;
                    return vec![Action::JoinLines {
                        count: 1,
                        preserve_spaces: false,
                    }];
                }
                KeyCode::Char('p') => {
                    let reg = grammar.pending_register.take();
                    let n = count.take().unwrap_or(1).max(1);
                    return vec![Action::Paste {
                        register: reg,
                        after: true,
                        count: n,
                    }];
                }
                KeyCode::Char('P') => {
                    let reg = grammar.pending_register.take();
                    let n = count.take().unwrap_or(1).max(1);
                    return vec![Action::Paste {
                        register: reg,
                        after: false,
                        count: n,
                    }];
                }
                KeyCode::Char('q') => {
                    if is_recording_macro {
                        *count = None;
                        return vec![Action::StopMacroRecord];
                    }
                    grammar.literal_arg = Some(LiteralArg::RecordMacro);
                    return Vec::new();
                }
                KeyCode::Char('m') => {
                    grammar.literal_arg = Some(LiteralArg::SetMark);
                    return Vec::new();
                }
                KeyCode::Char('\'') => {
                    grammar.literal_arg = Some(LiteralArg::JumpMark { linewise: true });
                    return Vec::new();
                }
                KeyCode::Char('`') => {
                    grammar.literal_arg = Some(LiteralArg::JumpMark { linewise: false });
                    return Vec::new();
                }
                KeyCode::Char('f') => {
                    grammar.literal_arg = Some(LiteralArg::FindChar(FindCharKind::Forward));
                    return Vec::new();
                }
                KeyCode::Char('F') => {
                    grammar.literal_arg = Some(LiteralArg::FindChar(FindCharKind::Backward));
                    return Vec::new();
                }
                KeyCode::Char('t') => {
                    grammar.literal_arg = Some(LiteralArg::FindChar(FindCharKind::TillForward));
                    return Vec::new();
                }
                KeyCode::Char('T') => {
                    grammar.literal_arg = Some(LiteralArg::FindChar(FindCharKind::TillBackward));
                    return Vec::new();
                }
                KeyCode::Char(':') => {
                    *count = None;
                    grammar.clear();
                    // Vim prefills the Visual range: `:'<,'>`.
                    let mut actions = vec![Action::ExitVisual, Action::EnterCommand];
                    actions.extend("'<,'>".chars().map(Action::CommandInput));
                    return actions;
                }
                KeyCode::Char('/') => {
                    let n = count.take();
                    grammar.clear();
                    grammar.search_count = n;
                    return vec![Action::EnterSearch(SearchDirection::Forward)];
                }
                KeyCode::Char('?') => {
                    let n = count.take();
                    grammar.clear();
                    grammar.search_count = n;
                    return vec![Action::EnterSearch(SearchDirection::Backward)];
                }
                KeyCode::Char('n') => {
                    let n = count.take().unwrap_or(1).max(1);
                    return vec![Action::RepeatSearch {
                        reverse: false,
                        count: n,
                    }];
                }
                KeyCode::Char('N') => {
                    let n = count.take().unwrap_or(1).max(1);
                    return vec![Action::RepeatSearch {
                        reverse: true,
                        count: n,
                    }];
                }
                KeyCode::Char('*') => {
                    let n = count.take().unwrap_or(1).max(1);
                    return vec![Action::SearchWordUnderCursor {
                        forward: true,
                        count: n,
                    }];
                }
                KeyCode::Char('#') => {
                    let n = count.take().unwrap_or(1).max(1);
                    return vec![Action::SearchWordUnderCursor {
                        forward: false,
                        count: n,
                    }];
                }
                _ => {}
            }
        } else if key == KeyPress::ctrl('v') {
            *count = None;
            return vec![Action::EnterVisual(VisualKind::Block)];
        } else if let Some(scroll_act) = match_ctrl_scroll_or_nav(key, count) {
            return vec![scroll_act];
        }

        if let Some(m) = builtin_motion_single_key(key, *count) {
            return emit_motion_or_operator(m, None, mode, count, grammar);
        }
        return Vec::new();
    }

    // 2. Operator-pending mode
    if *mode == Mode::OperatorPending {
        if is_abort_key(key) {
            grammar.clear();
            *count = None;
            *mode = Mode::Normal;
            return Vec::new();
        }
        if let Some(op2) = operator_from_key(key) {
            if grammar.pending_op.as_ref() == Some(&op2) {
                let op = grammar.pending_op.take().unwrap();
                let op_c = grammar.op_count.take().unwrap_or(1);
                let mot_c = count.take().unwrap_or(1);
                let total = op_c.saturating_mul(mot_c).clamp(1, 1_000_000);
                let reg = grammar.pending_register.take();
                *mode = Mode::Normal;
                return vec![Action::ApplyOperator {
                    op,
                    register: reg,
                    count: total,
                    target: OperatorTarget::Linewise,
                }];
            }
            grammar.clear();
            *count = None;
            *mode = Mode::Normal;
            return Vec::new();
        }
        if key.modifiers.is_empty() {
            match key.code {
                KeyCode::Char('i') => {
                    grammar.literal_arg = Some(LiteralArg::TextObject { inner: true });
                    return Vec::new();
                }
                KeyCode::Char('a') => {
                    grammar.literal_arg = Some(LiteralArg::TextObject { inner: false });
                    return Vec::new();
                }
                KeyCode::Char('f') => {
                    grammar.literal_arg = Some(LiteralArg::FindChar(FindCharKind::Forward));
                    return Vec::new();
                }
                KeyCode::Char('F') => {
                    grammar.literal_arg = Some(LiteralArg::FindChar(FindCharKind::Backward));
                    return Vec::new();
                }
                KeyCode::Char('t') => {
                    grammar.literal_arg = Some(LiteralArg::FindChar(FindCharKind::TillForward));
                    return Vec::new();
                }
                KeyCode::Char('T') => {
                    grammar.literal_arg = Some(LiteralArg::FindChar(FindCharKind::TillBackward));
                    return Vec::new();
                }
                KeyCode::Char('\'') => {
                    grammar.literal_arg = Some(LiteralArg::JumpMark { linewise: true });
                    return Vec::new();
                }
                KeyCode::Char('`') => {
                    grammar.literal_arg = Some(LiteralArg::JumpMark { linewise: false });
                    return Vec::new();
                }
                KeyCode::Char('/') => {
                    grammar.search_count = count.take();
                    return vec![Action::EnterSearch(SearchDirection::Forward)];
                }
                KeyCode::Char('?') => {
                    grammar.search_count = count.take();
                    return vec![Action::EnterSearch(SearchDirection::Backward)];
                }
                KeyCode::Char('n') => {
                    let n = count.take().unwrap_or(1).max(1);
                    return vec![Action::RepeatSearch {
                        reverse: false,
                        count: n,
                    }];
                }
                KeyCode::Char('N') => {
                    let n = count.take().unwrap_or(1).max(1);
                    return vec![Action::RepeatSearch {
                        reverse: true,
                        count: n,
                    }];
                }
                KeyCode::Char('*') => {
                    let n = count.take().unwrap_or(1).max(1);
                    return vec![Action::SearchWordUnderCursor {
                        forward: true,
                        count: n,
                    }];
                }
                KeyCode::Char('#') => {
                    let n = count.take().unwrap_or(1).max(1);
                    return vec![Action::SearchWordUnderCursor {
                        forward: false,
                        count: n,
                    }];
                }
                _ => {}
            }
        }
        if let Some(m) = builtin_motion_single_key(key, *count) {
            return emit_motion_or_operator(m, None, mode, count, grammar);
        }
        grammar.clear();
        *count = None;
        *mode = Mode::Normal;
        return Vec::new();
    }

    // 3. Normal mode
    if let Some(op) = operator_from_key(key) {
        grammar.pending_op = Some(op);
        grammar.op_count = count.take();
        *mode = Mode::OperatorPending;
        return Vec::new();
    }

    if let Some(ctrl_act) = match_ctrl_normal_action(key, count) {
        grammar.clear();
        return vec![ctrl_act];
    }

    if key.modifiers.is_empty() {
        match key.code {
            KeyCode::Char('"') => {
                grammar.literal_arg = Some(LiteralArg::Register);
                return Vec::new();
            }
            KeyCode::Char('f') => {
                grammar.literal_arg = Some(LiteralArg::FindChar(FindCharKind::Forward));
                return Vec::new();
            }
            KeyCode::Char('F') => {
                grammar.literal_arg = Some(LiteralArg::FindChar(FindCharKind::Backward));
                return Vec::new();
            }
            KeyCode::Char('t') => {
                grammar.literal_arg = Some(LiteralArg::FindChar(FindCharKind::TillForward));
                return Vec::new();
            }
            KeyCode::Char('T') => {
                grammar.literal_arg = Some(LiteralArg::FindChar(FindCharKind::TillBackward));
                return Vec::new();
            }
            KeyCode::Char('r') => {
                grammar.literal_arg = Some(LiteralArg::ReplaceChar);
                return Vec::new();
            }
            KeyCode::Char('m') => {
                grammar.literal_arg = Some(LiteralArg::SetMark);
                return Vec::new();
            }
            KeyCode::Char('\'') => {
                grammar.literal_arg = Some(LiteralArg::JumpMark { linewise: true });
                return Vec::new();
            }
            KeyCode::Char('`') => {
                grammar.literal_arg = Some(LiteralArg::JumpMark { linewise: false });
                return Vec::new();
            }
            KeyCode::Char('q') => {
                if is_recording_macro {
                    *count = None;
                    grammar.clear();
                    return vec![Action::StopMacroRecord];
                }
                grammar.literal_arg = Some(LiteralArg::RecordMacro);
                return Vec::new();
            }
            KeyCode::Char('@') => {
                grammar.literal_arg = Some(LiteralArg::PlayMacro);
                return Vec::new();
            }
            KeyCode::Char('v') => {
                *count = None;
                grammar.clear();
                return vec![Action::EnterVisual(VisualKind::Char)];
            }
            KeyCode::Char('V') => {
                *count = None;
                grammar.clear();
                return vec![Action::EnterVisual(VisualKind::Line)];
            }
            KeyCode::Char('D') => {
                let n = count.take().unwrap_or(1).max(1);
                let reg = grammar.pending_register.take();
                grammar.clear();
                return vec![Action::ApplyOperator {
                    op: OperatorKind::Delete,
                    register: reg,
                    count: n,
                    target: OperatorTarget::Motion {
                        motion: MotionKind::LineEnd,
                        count: n,
                    },
                }];
            }
            KeyCode::Char('C') => {
                let n = count.take().unwrap_or(1).max(1);
                let reg = grammar.pending_register.take();
                grammar.clear();
                return vec![Action::ApplyOperator {
                    op: OperatorKind::Change,
                    register: reg,
                    count: n,
                    target: OperatorTarget::Motion {
                        motion: MotionKind::LineEnd,
                        count: n,
                    },
                }];
            }
            KeyCode::Char('Y') => {
                let n = count.take().unwrap_or(1).max(1);
                let reg = grammar.pending_register.take();
                grammar.clear();
                return vec![Action::ApplyOperator {
                    op: OperatorKind::Yank,
                    register: reg,
                    count: n,
                    target: OperatorTarget::Motion {
                        motion: MotionKind::LineEnd,
                        count: n,
                    },
                }];
            }
            KeyCode::Char('s') => {
                let n = count.take().unwrap_or(1).max(1);
                let reg = grammar.pending_register.take();
                grammar.clear();
                return vec![Action::SubstituteChars {
                    register: reg,
                    count: n,
                }];
            }
            KeyCode::Char('S') => {
                let n = count.take().unwrap_or(1).max(1);
                let reg = grammar.pending_register.take();
                grammar.clear();
                return vec![Action::SubstituteLines {
                    register: reg,
                    count: n,
                }];
            }
            KeyCode::Char('x') | KeyCode::Delete => {
                let n = count.take().unwrap_or(1).max(1);
                let reg = grammar.pending_register.take();
                grammar.clear();
                if let Some(reg) = reg {
                    return vec![Action::ApplyOperator {
                        op: OperatorKind::Delete,
                        register: Some(reg),
                        count: n,
                        target: OperatorTarget::Motion {
                            motion: MotionKind::Right,
                            count: n,
                        },
                    }];
                }
                return vec![Action::DeleteCharUnderCursor(n)];
            }
            KeyCode::Char('X') => {
                let n = count.take().unwrap_or(1).max(1);
                let reg = grammar.pending_register.take();
                grammar.clear();
                if let Some(reg) = reg {
                    return vec![Action::ApplyOperator {
                        op: OperatorKind::Delete,
                        register: Some(reg),
                        count: n,
                        target: OperatorTarget::Motion {
                            motion: MotionKind::Left,
                            count: n,
                        },
                    }];
                }
                return vec![Action::DeleteCharBeforeCursor(n)];
            }
            KeyCode::Char('p') => {
                let n = count.take().unwrap_or(1).max(1);
                let reg = grammar.pending_register.take();
                grammar.clear();
                return vec![Action::Paste {
                    register: reg,
                    after: true,
                    count: n,
                }];
            }
            KeyCode::Char('P') => {
                let n = count.take().unwrap_or(1).max(1);
                let reg = grammar.pending_register.take();
                grammar.clear();
                return vec![Action::Paste {
                    register: reg,
                    after: false,
                    count: n,
                }];
            }
            KeyCode::Char('J') => {
                let n = count.take().unwrap_or(1).max(1);
                grammar.clear();
                return vec![Action::JoinLines {
                    count: n,
                    preserve_spaces: false,
                }];
            }
            KeyCode::Char('~') => {
                let n = count.take().unwrap_or(1).max(1);
                grammar.clear();
                return vec![Action::ToggleCaseChar(n)];
            }
            KeyCode::Char('u') => {
                let n = count.take().unwrap_or(1).max(1);
                grammar.clear();
                return vec![Action::Undo(n)];
            }
            KeyCode::Char('.') => {
                let c = count.take();
                grammar.clear();
                return vec![Action::RepeatLastChange(c)];
            }
            KeyCode::Char('i') => {
                let c = count.take().unwrap_or(1).max(1);
                grammar.clear();
                return vec![if c > 1 {
                    Action::EnterInsertCount(InsertPos::Before, c)
                } else {
                    Action::EnterInsert(InsertPos::Before)
                }];
            }
            KeyCode::Char('a') => {
                let c = count.take().unwrap_or(1).max(1);
                grammar.clear();
                return vec![if c > 1 {
                    Action::EnterInsertCount(InsertPos::After, c)
                } else {
                    Action::EnterInsert(InsertPos::After)
                }];
            }
            KeyCode::Char('I') => {
                let c = count.take().unwrap_or(1).max(1);
                grammar.clear();
                return vec![if c > 1 {
                    Action::EnterInsertCount(InsertPos::LineStart, c)
                } else {
                    Action::EnterInsert(InsertPos::LineStart)
                }];
            }
            KeyCode::Char('A') => {
                let c = count.take().unwrap_or(1).max(1);
                grammar.clear();
                return vec![if c > 1 {
                    Action::EnterInsertCount(InsertPos::LineEnd, c)
                } else {
                    Action::EnterInsert(InsertPos::LineEnd)
                }];
            }
            KeyCode::Char('o') => {
                let c = count.take().unwrap_or(1).max(1);
                grammar.clear();
                return vec![if c > 1 {
                    Action::EnterInsertCount(InsertPos::NewLineBelow, c)
                } else {
                    Action::EnterInsert(InsertPos::NewLineBelow)
                }];
            }
            KeyCode::Char('O') => {
                let c = count.take().unwrap_or(1).max(1);
                grammar.clear();
                return vec![if c > 1 {
                    Action::EnterInsertCount(InsertPos::NewLineAbove, c)
                } else {
                    Action::EnterInsert(InsertPos::NewLineAbove)
                }];
            }
            KeyCode::Char(':') => {
                *count = None;
                grammar.clear();
                return vec![Action::EnterCommand];
            }
            KeyCode::Char('/') => {
                let n = count.take();
                grammar.clear();
                grammar.search_count = n;
                return vec![Action::EnterSearch(SearchDirection::Forward)];
            }
            KeyCode::Char('?') => {
                let n = count.take();
                grammar.clear();
                grammar.search_count = n;
                return vec![Action::EnterSearch(SearchDirection::Backward)];
            }
            KeyCode::Char('n') => {
                let n = count.take().unwrap_or(1).max(1);
                grammar.clear();
                return vec![Action::RepeatSearch {
                    reverse: false,
                    count: n,
                }];
            }
            KeyCode::Char('N') => {
                let n = count.take().unwrap_or(1).max(1);
                grammar.clear();
                return vec![Action::RepeatSearch {
                    reverse: true,
                    count: n,
                }];
            }
            KeyCode::Char('*') => {
                let n = count.take().unwrap_or(1).max(1);
                grammar.clear();
                return vec![Action::SearchWordUnderCursor {
                    forward: true,
                    count: n,
                }];
            }
            KeyCode::Char('#') => {
                let n = count.take().unwrap_or(1).max(1);
                grammar.clear();
                return vec![Action::SearchWordUnderCursor {
                    forward: false,
                    count: n,
                }];
            }
            _ => {}
        }
    }

    if let Some(m) = builtin_motion_single_key(key, *count) {
        return emit_motion_or_operator(m, None, mode, count, grammar);
    }

    grammar.clear();
    *count = None;
    Vec::new()
}

fn match_ctrl_scroll_or_nav(key: KeyPress, count: &mut Option<usize>) -> Option<Action> {
    if key.modifiers != KeyModifiers::CTRL {
        return None;
    }
    match key.code {
        KeyCode::Char('d') => Some(Action::ScrollHalfDown(count.take())),
        KeyCode::Char('u') => Some(Action::ScrollHalfUp(count.take())),
        KeyCode::Char('f') => Some(Action::ScrollPageDown(count.take().unwrap_or(1).max(1))),
        KeyCode::Char('b') => Some(Action::ScrollPageUp(count.take().unwrap_or(1).max(1))),
        KeyCode::Char('e') => Some(Action::ScrollLineDown(count.take().unwrap_or(1).max(1))),
        KeyCode::Char('y') => Some(Action::ScrollLineUp(count.take().unwrap_or(1).max(1))),
        KeyCode::Char('o') => Some(Action::JumpBack(count.take().unwrap_or(1).max(1))),
        KeyCode::Char('i') => Some(Action::JumpForward(count.take().unwrap_or(1).max(1))),
        _ => None,
    }
}

fn match_ctrl_normal_action(key: KeyPress, count: &mut Option<usize>) -> Option<Action> {
    if key == KeyPress::ctrl('v') {
        *count = None;
        return Some(Action::EnterVisual(VisualKind::Block));
    }
    if key == KeyPress::ctrl('r') {
        return Some(Action::Redo(count.take().unwrap_or(1).max(1)));
    }
    if key == KeyPress::new(KeyCode::Tab, KeyModifiers::NONE) {
        // `<Tab>` in terminal maps to `<C-i>` in Vim jump list
        return Some(Action::JumpForward(count.take().unwrap_or(1).max(1)));
    }
    match_ctrl_scroll_or_nav(key, count)
}

pub(crate) fn longest_exact_prefix(
    registry: &KeymapRegistry,
    scopes: &[KeyScope],
    seq: &[KeyPress],
) -> Option<(usize, Action)> {
    for len in (1..=seq.len()).rev() {
        if let Some(action) = registry.resolve_exact(scopes, &seq[..len]) {
            return Some((len, action));
        }
    }
    None
}

pub(crate) fn apply_count_to_action(action: Action, count: Option<usize>) -> Action {
    let Some(c) = count else {
        return action;
    };
    let n = c.max(1);
    match action {
        Action::MoveLeft(_) => Action::MoveLeft(n),
        Action::MoveDown(_) => Action::MoveDown(n),
        Action::MoveUp(_) => Action::MoveUp(n),
        Action::MoveRight(_) => Action::MoveRight(n),
        Action::WordForward(_) => Action::WordForward(n),
        Action::WordBack(_) => Action::WordBack(n),
        Action::WordEnd(_) => Action::WordEnd(n),
        Action::LineEnd(_) => Action::LineEnd(n),
        Action::BufferStart(None) => Action::BufferStart(Some(c)),
        Action::BufferEnd(None) => Action::BufferEnd(Some(c)),
        Action::DeleteCharUnderCursor(_) => Action::DeleteCharUnderCursor(n),
        Action::DeleteCharBeforeCursor(_) => Action::DeleteCharBeforeCursor(n),
        Action::EnterInsert(pos) | Action::EnterInsertCount(pos, _) => {
            Action::EnterInsertCount(pos, n)
        }
        Action::Motion { kind, .. } => Action::Motion { kind, count: n },
        other => other,
    }
}

pub(crate) fn resolve_registry_step(
    registry: &KeymapRegistry,
    scopes: &[KeyScope],
    seq: &[KeyPress],
) -> KeyResolution {
    registry.resolve(scopes, seq)
}
