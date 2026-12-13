//! Crate-local key representation, layered keymap scopes, and `KeymapRegistry`.

use std::collections::BTreeMap;
use std::fmt;

use compact_str::CompactString;
use ruvi_core::editor::{BufferId, FloatId};

use crate::actions::{Action, ModalError, Mode};

/// Modifier keys held during a [`KeyPress`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct KeyModifiers {
    /// Shift modifier.
    pub shift: bool,
    /// Control modifier.
    pub ctrl: bool,
    /// Alt / Meta modifier.
    pub alt: bool,
}

impl KeyModifiers {
    /// No modifiers active.
    pub const NONE: Self = Self {
        shift: false,
        ctrl: false,
        alt: false,
    };
    /// Shift modifier active.
    pub const SHIFT: Self = Self {
        shift: true,
        ctrl: false,
        alt: false,
    };
    /// Control modifier active.
    pub const CTRL: Self = Self {
        shift: false,
        ctrl: true,
        alt: false,
    };
    /// Alt / Meta modifier active.
    pub const ALT: Self = Self {
        shift: false,
        ctrl: false,
        alt: true,
    };

    /// Creates a [`KeyModifiers`] mask from explicit flags.
    #[must_use]
    pub const fn new(shift: bool, ctrl: bool, alt: bool) -> Self {
        Self { shift, ctrl, alt }
    }

    /// Returns `true` when no modifiers are pressed.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        !self.shift && !self.ctrl && !self.alt
    }
}

/// Logical key identity decoupled from terminal backend crates such as `crossterm`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum KeyCode {
    /// Printable Unicode scalar character (including `' '` for space).
    Char(char),
    /// Enter / Return (`<CR>`).
    Enter,
    /// Escape (`<Esc>`).
    Esc,
    /// Backspace (`<BS>`).
    Backspace,
    /// Tab (`<Tab>`).
    Tab,
    /// Shift-Tab (`<S-Tab>`).
    BackTab,
    /// Left arrow (`<Left>`).
    Left,
    /// Down arrow (`<Down>`).
    Down,
    /// Up arrow (`<Up>`).
    Up,
    /// Right arrow (`<Right>`).
    Right,
    /// Home (`<Home>`).
    Home,
    /// End (`<End>`).
    End,
    /// Page Up (`<PageUp>`).
    PageUp,
    /// Page Down (`<PageDown>`).
    PageDown,
    /// Delete (`<Del>`).
    Delete,
    /// Insert (`<Insert>`).
    Insert,
    /// Function key `F1`..=`F24`.
    F(u8),
}

/// Single normalized key event consumed by [`crate::ModalEngine`] and [`KeymapRegistry`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct KeyPress {
    /// Logical key code.
    pub code: KeyCode,
    /// Active modifier flags.
    pub modifiers: KeyModifiers,
}

impl KeyPress {
    /// Creates a [`KeyPress`] from a [`KeyCode`] and [`KeyModifiers`].
    #[must_use]
    pub const fn new(code: KeyCode, modifiers: KeyModifiers) -> Self {
        Self { code, modifiers }
    }

    /// Creates a plain character [`KeyPress`] with no modifiers.
    #[must_use]
    pub const fn char(ch: char) -> Self {
        Self {
            code: KeyCode::Char(ch),
            modifiers: KeyModifiers::NONE,
        }
    }

    /// Creates a `<C-...>` character [`KeyPress`], normalizing ASCII letters to lowercase.
    #[must_use]
    pub const fn ctrl(ch: char) -> Self {
        Self {
            code: KeyCode::Char(ch.to_ascii_lowercase()),
            modifiers: KeyModifiers::CTRL,
        }
    }

    /// Creates an `<A-...>` / `<M-...>` character [`KeyPress`].
    #[must_use]
    pub const fn alt(ch: char) -> Self {
        Self {
            code: KeyCode::Char(ch),
            modifiers: KeyModifiers::ALT,
        }
    }

    /// Normalizes terminal quirks (e.g. resolving shifted `Char` keys and stripping
    /// redundant `shift`, lowercasing `<C-A>` -> `<C-a>`, and unifying `<S-Tab>`).
    #[must_use]
    pub fn normalized(self) -> Self {
        match self.code {
            KeyCode::Char(ch) => {
                if self.modifiers.ctrl {
                    let norm_ch = if ch.is_ascii_uppercase() {
                        ch.to_ascii_lowercase()
                    } else {
                        ch
                    };
                    Self {
                        code: KeyCode::Char(norm_ch),
                        modifiers: self.modifiers,
                    }
                } else {
                    let norm_ch = if self.modifiers.shift {
                        shift_char(ch)
                    } else {
                        ch
                    };
                    Self {
                        code: KeyCode::Char(norm_ch),
                        modifiers: KeyModifiers::new(false, false, self.modifiers.alt),
                    }
                }
            }
            KeyCode::Tab if self.modifiers.shift => Self {
                code: KeyCode::BackTab,
                modifiers: KeyModifiers::new(false, self.modifiers.ctrl, self.modifiers.alt),
            },
            KeyCode::BackTab => Self {
                code: KeyCode::BackTab,
                modifiers: KeyModifiers::new(false, self.modifiers.ctrl, self.modifiers.alt),
            },
            _ => self,
        }
    }

    /// Formats this key press in Vim angle-bracket notation (e.g. `<C-Left>`, `<Space>`, `u`).
    #[must_use]
    pub fn to_notation(self) -> String {
        let norm = self.normalized();
        let has_mods = !norm.modifiers.is_empty();

        let mod_prefix = {
            let mut p = String::new();
            if norm.modifiers.ctrl {
                p.push_str("C-");
            }
            if norm.modifiers.alt {
                p.push_str("M-");
            }
            if norm.modifiers.shift {
                p.push_str("S-");
            }
            p
        };

        match norm.code {
            KeyCode::Char(' ') => format!("<{mod_prefix}Space>"),
            KeyCode::Char('<') if !has_mods => "<lt>".to_owned(),
            KeyCode::Char(ch) if !has_mods => ch.to_string(),
            KeyCode::Char(ch) => format!("<{mod_prefix}{ch}>"),
            KeyCode::Enter => format!("<{mod_prefix}CR>"),
            KeyCode::Esc => format!("<{mod_prefix}Esc>"),
            KeyCode::Backspace => format!("<{mod_prefix}BS>"),
            KeyCode::Tab => format!("<{mod_prefix}Tab>"),
            KeyCode::BackTab => format!("<{mod_prefix}S-Tab>"),
            KeyCode::Left => format!("<{mod_prefix}Left>"),
            KeyCode::Down => format!("<{mod_prefix}Down>"),
            KeyCode::Up => format!("<{mod_prefix}Up>"),
            KeyCode::Right => format!("<{mod_prefix}Right>"),
            KeyCode::Home => format!("<{mod_prefix}Home>"),
            KeyCode::End => format!("<{mod_prefix}End>"),
            KeyCode::PageUp => format!("<{mod_prefix}PageUp>"),
            KeyCode::PageDown => format!("<{mod_prefix}PageDown>"),
            KeyCode::Delete => format!("<{mod_prefix}Del>"),
            KeyCode::Insert => format!("<{mod_prefix}Insert>"),
            KeyCode::F(n) => format!("<{mod_prefix}F{n}>"),
        }
    }
}

/// Sort key for hint lists: plain characters alphabetically (lowercase before
/// uppercase of the same letter), then keys with modifiers or special keys.
#[must_use]
pub fn hint_key_order(key: KeyPress) -> (u8, char, bool, String) {
    match key.code {
        KeyCode::Char(ch) if key.modifiers.is_empty() || key.modifiers == KeyModifiers::SHIFT => {
            let class = if ch.is_ascii_alphanumeric() { 0 } else { 1 };
            (
                class,
                ch.to_ascii_lowercase(),
                ch.is_ascii_uppercase(),
                String::new(),
            )
        }
        _ => (2, '\0', false, key.to_notation()),
    }
}

impl fmt::Display for KeyPress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_notation())
    }
}

/// The keys that `<leader>` and `<localleader>` stand for in key notation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Leaders {
    /// Key written as `<leader>`.
    pub leader: KeyPress,
    /// Key written as `<localleader>`.
    pub localleader: KeyPress,
}

impl Leaders {
    /// Both leaders set to `<Space>`, like Rue's Neovim config.
    pub const DEFAULT: Self = Self {
        leader: KeyPress::char(' '),
        localleader: KeyPress::char(' '),
    };
}

impl Default for Leaders {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Ordered sequence of normalized [`KeyPress`] events forming a keymap LHS or pending buffer.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct KeySequence(pub Vec<KeyPress>);

impl KeySequence {
    /// Creates an empty [`KeySequence`].
    #[must_use]
    pub const fn new() -> Self {
        Self(Vec::new())
    }

    /// Creates a normalized [`KeySequence`] from a vector of [`KeyPress`] items.
    #[must_use]
    pub fn from_presses(presses: Vec<KeyPress>) -> Self {
        Self(presses.into_iter().map(KeyPress::normalized).collect())
    }

    /// Parses Vim key notation into a normalized [`KeySequence`].
    ///
    /// Supports `<leader>` (expanded to `<Space>` unless set otherwise), `<Space>`, `<Esc>`, `<CR>`, `<BS>`,
    /// `<Tab>`, `<S-Tab>`, `<Left>`/`<Down>`/`<Up>`/`<Right>`, `<C-...>`, `<M-...>`/`<A-...>`,
    /// `<S-...>`, `<F1>`..`<F24>`, `<lt>`, `<gt>`, `<Bslash>`, `<Bar>`, and plain UTF-8 characters.
    pub fn parse(notation: &str) -> Result<Self, ModalError> {
        Self::parse_with(notation, Leaders::DEFAULT)
    }

    /// Like [`KeySequence::parse`], with `<leader>` / `<localleader>` set to `leaders`.
    pub fn parse_with(notation: &str, leaders: Leaders) -> Result<Self, ModalError> {
        let mut keys = Vec::new();
        let mut rest = notation;

        while !rest.is_empty() {
            if let Some(after_open) = rest.strip_prefix('<') {
                let Some(close_idx) = after_open.find('>') else {
                    return Err(ModalError::InvalidKeyNotation(format!(
                        "unclosed '<' in key sequence: {notation:?}"
                    )));
                };
                let token = &after_open[..close_idx];
                if token.is_empty() {
                    return Err(ModalError::InvalidKeyNotation(format!(
                        "empty '<>' token in key sequence: {notation:?}"
                    )));
                }
                keys.push(parse_bracket_token(token, leaders)?);
                rest = &after_open[close_idx + 1..];
            } else {
                let mut chars = rest.chars();
                if let Some(ch) = chars.next() {
                    keys.push(KeyPress::char(ch).normalized());
                    rest = chars.as_str();
                }
            }
        }

        Ok(Self(keys))
    }

    /// Appends a normalized [`KeyPress`] to the sequence.
    pub fn push(&mut self, key: KeyPress) {
        self.0.push(key.normalized());
    }

    /// Clears all keys from the sequence.
    pub fn clear(&mut self) {
        self.0.clear();
    }

    /// Returns `true` if the sequence has no keys.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Returns the number of key presses in the sequence.
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Returns the underlying slice of [`KeyPress`] events.
    #[must_use]
    pub fn as_slice(&self) -> &[KeyPress] {
        &self.0
    }

    /// Returns `true` if `self` begins with `prefix`.
    #[must_use]
    pub fn starts_with(&self, prefix: &[KeyPress]) -> bool {
        self.0.starts_with(prefix)
    }

    /// Formats the full key sequence in Vim notation.
    #[must_use]
    pub fn to_notation(&self) -> String {
        let mut out = String::new();
        for key in &self.0 {
            out.push_str(&key.to_notation());
        }
        out
    }
}

impl fmt::Display for KeySequence {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_notation())
    }
}

#[expect(clippy::too_many_lines, reason = "legacy, see AGENTS.md rule 9")]
fn parse_bracket_token(token: &str, leaders: Leaders) -> Result<KeyPress, ModalError> {
    let mut modifiers = KeyModifiers::NONE;
    let mut key_part = token;

    loop {
        if key_part.len() >= 2 {
            let bytes = key_part.as_bytes();
            if bytes[1] == b'-' {
                match bytes[0].to_ascii_uppercase() {
                    b'C' => {
                        modifiers.ctrl = true;
                        key_part = &key_part[2..];
                        continue;
                    }
                    b'M' | b'A' => {
                        modifiers.alt = true;
                        key_part = &key_part[2..];
                        continue;
                    }
                    b'S' => {
                        modifiers.shift = true;
                        key_part = &key_part[2..];
                        continue;
                    }
                    _ => {}
                }
            }
        }
        break;
    }

    if key_part.is_empty() {
        return Err(ModalError::InvalidKeyNotation(format!(
            "missing key after modifiers in <{token}>"
        )));
    }

    let lower = key_part.to_ascii_lowercase();
    let code = match lower.as_str() {
        "leader" | "localleader" => {
            let base = if lower == "leader" {
                leaders.leader
            } else {
                leaders.localleader
            };
            return Ok(KeyPress::new(
                base.code,
                KeyModifiers::new(
                    modifiers.shift || base.modifiers.shift,
                    modifiers.ctrl || base.modifiers.ctrl,
                    modifiers.alt || base.modifiers.alt,
                ),
            )
            .normalized());
        }
        "space" => KeyCode::Char(' '),
        "esc" | "escape" => KeyCode::Esc,
        "cr" | "enter" | "return" => KeyCode::Enter,
        "bs" | "backspace" => KeyCode::Backspace,
        "tab" => {
            if modifiers.shift && !modifiers.ctrl && !modifiers.alt {
                modifiers.shift = false;
                KeyCode::BackTab
            } else {
                KeyCode::Tab
            }
        }
        "backtab" => KeyCode::BackTab,
        "left" => KeyCode::Left,
        "down" => KeyCode::Down,
        "up" => KeyCode::Up,
        "right" => KeyCode::Right,
        "home" => KeyCode::Home,
        "end" => KeyCode::End,
        "pageup" | "page_up" => KeyCode::PageUp,
        "pagedown" | "page_down" => KeyCode::PageDown,
        "del" | "delete" => KeyCode::Delete,
        "ins" | "insert" => KeyCode::Insert,
        "lt" => KeyCode::Char('<'),
        "gt" => KeyCode::Char('>'),
        "bslash" => KeyCode::Char('\\'),
        "bar" => KeyCode::Char('|'),
        _ if lower.starts_with('f') && lower.len() <= 3 => {
            if let Ok(n) = lower[1..].parse::<u8>()
                && (1..=24).contains(&n)
            {
                KeyCode::F(n)
            } else {
                return Err(ModalError::InvalidKeyNotation(format!(
                    "unknown key token <{token}>"
                )));
            }
        }
        _ => {
            let mut chars = key_part.chars();
            match (chars.next(), chars.next()) {
                (Some(ch), None) => KeyCode::Char(ch),
                _ => {
                    return Err(ModalError::InvalidKeyNotation(format!(
                        "unknown key token <{token}>"
                    )));
                }
            }
        }
    };

    Ok(KeyPress::new(code, modifiers).normalized())
}

/// Layered keybinding scope ordered by precedence:
/// `Popup > Buffer > ModeFiletype > Global`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum KeyScope {
    /// Highest-precedence scope active while a floating popup window has focus.
    Popup(FloatId),
    /// Buffer-local keymap scope (e.g. quickfix, file tree, diff review).
    Buffer(BufferId),
    /// Filetype- and mode-specific keymap scope.
    ModeFiletype {
        /// Target editing mode.
        mode: Mode,
        /// Target buffer filetype (e.g. `"rust"`, `"markdown"`).
        filetype: CompactString,
    },
    /// Global mode-wide keymap scope.
    Global(Mode),
}

/// Active context used to build the ordered scope search chain for key resolution.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScopeContext {
    /// Currently focused floating popup window, if any.
    pub popup: Option<FloatId>,
    /// Currently active buffer identifier.
    pub buffer_id: BufferId,
    /// Optional filetype of the active buffer.
    pub filetype: Option<CompactString>,
}

impl ScopeContext {
    /// Creates a [`ScopeContext`] for `buffer_id` with no popup or filetype.
    #[must_use]
    pub const fn new(buffer_id: BufferId) -> Self {
        Self {
            popup: None,
            buffer_id,
            filetype: None,
        }
    }

    /// Attaches a focused [`FloatId`] popup to this scope context.
    #[must_use]
    pub const fn with_popup(mut self, popup: FloatId) -> Self {
        self.popup = Some(popup);
        self
    }

    /// Attaches a buffer filetype string to this scope context.
    #[must_use]
    pub fn with_filetype(mut self, filetype: impl Into<CompactString>) -> Self {
        self.filetype = Some(filetype.into());
        self
    }

    /// Returns active [`KeyScope`]s ordered strictly from highest to lowest precedence:
    /// `Popup > Buffer > ModeFiletype > Global`.
    #[must_use]
    pub fn scopes_in_order(&self, mode: Mode) -> Vec<KeyScope> {
        let mut scopes = Vec::with_capacity(4);
        if let Some(float_id) = self.popup {
            scopes.push(KeyScope::Popup(float_id));
        }
        scopes.push(KeyScope::Buffer(self.buffer_id));
        if let Some(ref ft) = self.filetype {
            scopes.push(KeyScope::ModeFiletype {
                mode,
                filetype: ft.clone(),
            });
        }
        scopes.push(KeyScope::Global(mode));
        scopes
    }
}

/// Single keymap binding entry exposed for inspection by `which_key` and `<leader>sk`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeymapEntry {
    /// Key sequence bound to `action`.
    pub sequence: KeySequence,
    /// Action dispatched when `sequence` resolves.
    pub action: Action,
    /// Human-readable description shown in `which_key` / keymap pickers.
    pub description: CompactString,
}

/// Result of resolving a candidate key sequence against layered scopes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyResolution {
    /// `seq` uniquely matched an action and has no longer prefix extensions in active scopes.
    Exact(Action),
    /// At least one binding in active scopes has `seq` as a strict prefix; wait for more keys or `timeoutlen`.
    Pending,
    /// No binding in active scopes matches or extends `seq`.
    Unmatched,
}

/// Layered keymap registry mapping `(KeyScope, KeySequence)` to `(Action, description)`.
#[derive(Clone, Debug, Default)]
pub struct KeymapRegistry {
    leaders: Leaders,
    bindings: BTreeMap<KeyScope, BTreeMap<KeySequence, (Action, CompactString)>>,
    groups: BTreeMap<KeySequence, CompactString>,
}

/// One possible next key after a pending prefix, for key hint popups.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyContinuation {
    /// The next key.
    pub key: KeyPress,
    /// The binding's description, or the group label when `group` is set.
    pub description: CompactString,
    /// `true` when more keys follow (the key opens a group of bindings).
    pub group: bool,
}

impl KeymapRegistry {
    /// Creates an empty [`KeymapRegistry`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates an empty registry whose `<leader>` / `<localleader>` are `leaders`.
    #[must_use]
    pub fn with_leaders(leaders: Leaders) -> Self {
        Self {
            leaders,
            ..Self::default()
        }
    }

    /// The keys `<leader>` and `<localleader>` stand for in this registry.
    #[must_use]
    pub const fn leaders(&self) -> Leaders {
        self.leaders
    }

    /// Binds `seq` in `scope` to `(action, description)`, normalizing key presses.
    pub fn bind(
        &mut self,
        scope: KeyScope,
        seq: KeySequence,
        action: Action,
        description: impl Into<CompactString>,
    ) {
        let normalized = KeySequence::from_presses(seq.0);
        self.bindings
            .entry(scope)
            .or_default()
            .insert(normalized, (action, description.into()));
    }

    /// Parses `notation` (supporting `<leader>` as `<Space>`) and binds it in `scope`.
    pub fn bind_notation(
        &mut self,
        scope: KeyScope,
        notation: &str,
        action: Action,
        description: impl Into<CompactString>,
    ) -> Result<(), ModalError> {
        let seq = KeySequence::parse_with(notation, self.leaders)?;
        self.bind(scope, seq, action, description);
        Ok(())
    }

    /// Removes a binding for `seq` in `scope`, returning the previous `(Action, description)` if present.
    pub fn unbind(
        &mut self,
        scope: &KeyScope,
        seq: &KeySequence,
    ) -> Option<(Action, CompactString)> {
        let normalized = KeySequence::from_presses(seq.0.clone());
        let removed = self
            .bindings
            .get_mut(scope)
            .and_then(|map| map.remove(&normalized));
        if self.bindings.get(scope).is_some_and(BTreeMap::is_empty) {
            self.bindings.remove(scope);
        }
        removed
    }

    /// Names the group of bindings under `prefix` (`<leader>s` = `Search`), for key hints.
    ///
    /// # Errors
    /// Fails when `prefix` is not valid key notation.
    pub fn set_group_label(
        &mut self,
        prefix: &str,
        label: impl Into<CompactString>,
    ) -> Result<(), ModalError> {
        let seq = KeySequence::parse_with(prefix, self.leaders)?;
        self.groups.insert(seq, label.into());
        Ok(())
    }

    /// The label set with [`KeymapRegistry::set_group_label`] for `prefix`, if any.
    #[must_use]
    pub fn group_label(&self, prefix: &[KeyPress]) -> Option<&str> {
        self.groups
            .iter()
            .find(|(k, _)| k.as_slice() == prefix)
            .map(|(_, v)| v.as_str())
    }

    /// The keys that can follow `prefix` in `scopes_in_order`, one entry per
    /// key: a binding's description, or a group when longer bindings continue
    /// with that key. Higher-precedence scopes win; sorted by key.
    #[must_use]
    pub fn continuations(
        &self,
        scopes_in_order: &[KeyScope],
        prefix: &[KeyPress],
    ) -> Vec<KeyContinuation> {
        let prefix: Vec<KeyPress> = prefix.iter().copied().map(KeyPress::normalized).collect();
        let mut out: Vec<KeyContinuation> = Vec::new();
        for scope in scopes_in_order {
            let Some(map) = self.bindings.get(scope) else {
                continue;
            };
            for (seq, (action, desc)) in map {
                // A disabled key (`Action::NoOp`) is not worth a hint.
                if *action == Action::NoOp || seq.len() <= prefix.len() || !seq.starts_with(&prefix)
                {
                    continue;
                }
                let key = seq.as_slice()[prefix.len()];
                let group = seq.len() > prefix.len() + 1;
                match out.iter_mut().find(|c| c.key == key) {
                    // A key that both runs a binding and starts longer ones
                    // is shown as a group, like which-key does.
                    Some(existing) => existing.group |= group,
                    None => out.push(KeyContinuation {
                        key,
                        description: if group {
                            CompactString::default()
                        } else {
                            desc.clone()
                        },
                        group,
                    }),
                }
            }
        }
        for c in &mut out {
            if c.group {
                let mut next = prefix.clone();
                next.push(c.key);
                c.description = self.group_label(&next).map_or_else(
                    || {
                        let n = self.count_under(scopes_in_order, &next);
                        CompactString::from(format!("{n} keymap{}", if n == 1 { "" } else { "s" }))
                    },
                    CompactString::from,
                );
            }
        }
        crate::hints::sort(&mut out);
        out
    }

    fn count_under(&self, scopes_in_order: &[KeyScope], prefix: &[KeyPress]) -> usize {
        let mut seen: Vec<&KeySequence> = Vec::new();
        for scope in scopes_in_order {
            if let Some(map) = self.bindings.get(scope) {
                for (seq, (action, _)) in map {
                    if *action != Action::NoOp
                        && seq.len() > prefix.len()
                        && seq.starts_with(prefix)
                        && !seen.contains(&seq)
                    {
                        seen.push(seq);
                    }
                }
            }
        }
        seen.len()
    }

    /// A binding in `scope` that is `seq`, starts with `seq` or is a start of
    /// `seq`, if any; an exact match comes first. Disabled keys
    /// ([`Action::NoOp`]) count: someone chose to turn them off.
    #[must_use]
    pub fn overlapping_entry(&self, scope: &KeyScope, seq: &[KeyPress]) -> Option<KeymapEntry> {
        let seq: Vec<KeyPress> = seq.iter().copied().map(KeyPress::normalized).collect();
        let map = self.bindings.get(scope)?;
        let overlaps = |k: &KeySequence| k.starts_with(&seq) || seq.starts_with(k.as_slice());
        let entry = |(k, (action, desc)): (&KeySequence, &(Action, CompactString))| KeymapEntry {
            sequence: k.clone(),
            action: action.clone(),
            description: desc.clone(),
        };
        map.get_key_value(&KeySequence(seq.clone()))
            .map(entry)
            .or_else(|| map.iter().find(|(k, _)| overlaps(k)).map(entry))
    }

    /// Whether a binding in `scope` is longer than `prefix` and starts with it,
    /// so typing `prefix` already waits for more keys.
    #[must_use]
    pub fn has_longer(&self, scope: &KeyScope, prefix: &[KeyPress]) -> bool {
        let prefix: Vec<KeyPress> = prefix.iter().copied().map(KeyPress::normalized).collect();
        self.bindings.get(scope).is_some_and(|map| {
            map.keys()
                .any(|k| k.len() > prefix.len() && k.starts_with(&prefix))
        })
    }

    /// Returns all entries bound directly in `scope` in deterministic sequence order.
    #[must_use]
    pub fn entries_for_scope(&self, scope: &KeyScope) -> Vec<KeymapEntry> {
        let Some(map) = self.bindings.get(scope) else {
            return Vec::new();
        };
        map.iter()
            .map(|(seq, (action, desc))| KeymapEntry {
                sequence: seq.clone(),
                action: action.clone(),
                description: desc.clone(),
            })
            .collect()
    }

    /// Returns all entries across all scopes for picker introspection (`<leader>sk`).
    #[must_use]
    pub fn all_entries(&self) -> Vec<(KeyScope, KeymapEntry)> {
        let mut out = Vec::new();
        for (scope, map) in &self.bindings {
            for (seq, (action, desc)) in map {
                if *action == Action::NoOp {
                    continue;
                }
                out.push((
                    scope.clone(),
                    KeymapEntry {
                        sequence: seq.clone(),
                        action: action.clone(),
                        description: desc.clone(),
                    },
                ));
            }
        }
        out
    }

    /// Resolves `seq` across `scopes_in_order` (expected highest precedence first).
    ///
    /// Returns [`KeyResolution::Pending`] when any active scope holds a longer
    /// sequence strictly extending `seq`; otherwise returns [`KeyResolution::Exact`]
    /// for the highest-precedence exact match, or [`KeyResolution::Unmatched`].
    #[must_use]
    pub fn resolve(&self, scopes_in_order: &[KeyScope], seq: &[KeyPress]) -> KeyResolution {
        if seq.is_empty() {
            return KeyResolution::Unmatched;
        }
        let norm_seq: Vec<KeyPress> = seq.iter().copied().map(KeyPress::normalized).collect();

        let mut exact: Option<Action> = None;
        let mut has_longer_prefix = false;

        for scope in scopes_in_order {
            let Some(map) = self.bindings.get(scope) else {
                continue;
            };

            if exact.is_none()
                && let Some((action, _)) = map.iter().find_map(|(k, v)| {
                    if k.as_slice() == norm_seq.as_slice() {
                        Some(v)
                    } else {
                        None
                    }
                })
            {
                exact = Some(action.clone());
            }

            if !has_longer_prefix
                && map
                    .keys()
                    .any(|k| k.len() > norm_seq.len() && k.starts_with(&norm_seq))
            {
                has_longer_prefix = true;
            }

            if exact.is_some() && has_longer_prefix {
                break;
            }
        }

        if has_longer_prefix {
            KeyResolution::Pending
        } else if let Some(action) = exact {
            KeyResolution::Exact(action)
        } else {
            KeyResolution::Unmatched
        }
    }

    /// Resolves an exact match for `seq` across `scopes_in_order`, ignoring longer prefixes
    /// (used when `timeoutlen` expires or when flushing a fallback prefix).
    #[must_use]
    pub fn resolve_exact(&self, scopes_in_order: &[KeyScope], seq: &[KeyPress]) -> Option<Action> {
        if seq.is_empty() {
            return None;
        }
        let norm_seq: Vec<KeyPress> = seq.iter().copied().map(KeyPress::normalized).collect();

        for scope in scopes_in_order {
            let Some(map) = self.bindings.get(scope) else {
                continue;
            };
            if let Some((action, _)) = map.iter().find_map(|(k, v)| {
                if k.as_slice() == norm_seq.as_slice() {
                    Some(v)
                } else {
                    None
                }
            }) {
                return Some(action.clone());
            }
        }
        None
    }
}

/// Applies shift transformation when a terminal emits an unshifted character with `SHIFT`
/// (e.g., Kitty `CSI u` without alternate key reporting).
fn shift_char(ch: char) -> char {
    if ch.is_ascii_lowercase() {
        return ch.to_ascii_uppercase();
    }
    match ch {
        '1' => '!',
        '2' => '@',
        '3' => '#',
        '4' => '$',
        '5' => '%',
        '6' => '^',
        '7' => '&',
        '8' => '*',
        '9' => '(',
        '0' => ')',
        '-' => '_',
        '=' => '+',
        '[' => '{',
        ']' => '}',
        '\\' => '|',
        ';' => ':',
        '\'' => '"',
        ',' => '<',
        '.' => '>',
        '/' => '?',
        '`' => '~',
        _ => {
            if ch.is_lowercase() {
                let mut upper = ch.to_uppercase();
                if let (Some(u), None) = (upper.next(), upper.next()) {
                    return u;
                }
            }
            ch
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shifted_char_normalization_handles_ascii_us_punctuation_and_unicode() {
        // ASCII letters (e.g. CSI 97;2u / CSI 97::97;2u -> Char('a') + SHIFT)
        assert_eq!(
            KeyPress::new(KeyCode::Char('a'), KeyModifiers::SHIFT).normalized(),
            KeyPress::char('A')
        );
        assert_eq!(
            KeyPress::new(KeyCode::Char('g'), KeyModifiers::SHIFT).normalized(),
            KeyPress::char('G')
        );
        assert_eq!(
            KeyPress::new(KeyCode::Char('A'), KeyModifiers::SHIFT).normalized(),
            KeyPress::char('A')
        );

        // US punctuation and digit fallback table
        let us_pairs = [
            ('1', '!'),
            ('2', '@'),
            ('3', '#'),
            ('4', '$'),
            ('5', '%'),
            ('6', '^'),
            ('7', '&'),
            ('8', '*'),
            ('9', '('),
            ('0', ')'),
            ('-', '_'),
            ('=', '+'),
            ('[', '{'),
            (']', '}'),
            ('\\', '|'),
            (';', ':'),
            ('\'', '"'),
            (',', '<'),
            ('.', '>'),
            ('/', '?'),
            ('`', '~'),
        ];
        for (unshifted, shifted) in us_pairs {
            assert_eq!(
                KeyPress::new(KeyCode::Char(unshifted), KeyModifiers::SHIFT).normalized(),
                KeyPress::char(shifted),
                "shift_char failed for {unshifted:?}"
            );
            assert_eq!(
                KeyPress::new(KeyCode::Char(shifted), KeyModifiers::SHIFT).normalized(),
                KeyPress::char(shifted),
                "already-shifted char changed for {shifted:?}"
            );
        }

        // Non-ASCII single-char lowercase uppercase conversion (e.g. CSI 233;2u)
        assert_eq!(
            KeyPress::new(KeyCode::Char('é'), KeyModifiers::SHIFT).normalized(),
            KeyPress::char('É')
        );
        assert_eq!(
            KeyPress::new(KeyCode::Char('ç'), KeyModifiers::SHIFT).normalized(),
            KeyPress::char('Ç')
        );
        // Multi-char uppercase expansion ('ß' -> "SS") remains unchanged
        assert_eq!(
            KeyPress::new(KeyCode::Char('ß'), KeyModifiers::SHIFT).normalized(),
            KeyPress::char('ß')
        );
        // Space with SHIFT clears SHIFT
        assert_eq!(
            KeyPress::new(KeyCode::Char(' '), KeyModifiers::SHIFT).normalized(),
            KeyPress::char(' ')
        );
    }

    #[test]
    fn alt_shift_ctrl_shift_and_tab_normalization_unify_equivalents() {
        // Alt+Shift+a: legacy \x1bA (ALT|SHIFT), Kitty w/ alt key CSI 97:65;4u (ALT),
        // Kitty w/o alt key CSI 97;4u (a + ALT|SHIFT), and Vim notation <M-A> / <M-S-a>
        let legacy =
            KeyPress::new(KeyCode::Char('A'), KeyModifiers::new(true, false, true)).normalized();
        let kitty_alt_key = KeyPress::new(KeyCode::Char('A'), KeyModifiers::ALT).normalized();
        let kitty_no_alt_key =
            KeyPress::new(KeyCode::Char('a'), KeyModifiers::new(true, false, true)).normalized();
        let parsed_ma = KeySequence::parse("<M-A>").unwrap().as_slice()[0];
        let parsed_msa = KeySequence::parse("<M-S-a>").unwrap().as_slice()[0];
        let expected_alt = KeyPress::alt('A');
        assert_eq!(legacy, expected_alt);
        assert_eq!(kitty_alt_key, expected_alt);
        assert_eq!(kitty_no_alt_key, expected_alt);
        assert_eq!(parsed_ma, expected_alt);
        assert_eq!(parsed_msa, expected_alt);

        // Alt+Shift+; -> Alt+:
        assert_eq!(
            KeyPress::new(KeyCode::Char(';'), KeyModifiers::new(true, false, true)).normalized(),
            KeyPress::alt(':')
        );

        // Ctrl+a / Ctrl+A -> <C-a>, while Ctrl+Shift+a preserves SHIFT
        assert_eq!(KeyPress::ctrl('A'), KeyPress::ctrl('a'));
        assert_eq!(
            KeySequence::parse("<C-A>").unwrap().as_slice()[0],
            KeyPress::ctrl('a')
        );
        assert_eq!(
            KeyPress::new(KeyCode::Char('A'), KeyModifiers::new(true, true, false)).normalized(),
            KeyPress::new(KeyCode::Char('a'), KeyModifiers::new(true, true, false))
        );

        // <C-S-Tab> and CSI 9;6u (BackTab + CTRL | SHIFT) normalize identically
        let parsed_cs_tab = KeySequence::parse("<C-S-Tab>").unwrap().as_slice()[0];
        let kitty_cs_tab =
            KeyPress::new(KeyCode::BackTab, KeyModifiers::new(true, true, false)).normalized();
        let expected_cs_tab = KeyPress::new(KeyCode::BackTab, KeyModifiers::CTRL);
        assert_eq!(parsed_cs_tab, expected_cs_tab);
        assert_eq!(kitty_cs_tab, expected_cs_tab);

        // <A-S-Tab> and <C-A-S-Tab> normalize to BackTab preserving ctrl/alt
        assert_eq!(
            KeySequence::parse("<A-S-Tab>").unwrap().as_slice()[0],
            KeyPress::new(KeyCode::BackTab, KeyModifiers::ALT)
        );
        assert_eq!(
            KeyPress::new(KeyCode::Tab, KeyModifiers::new(true, true, true)).normalized(),
            KeyPress::new(KeyCode::BackTab, KeyModifiers::new(false, true, true))
        );
    }

    #[test]
    fn parse_bracket_token_supports_gt_and_lt() {
        assert_eq!(
            KeySequence::parse("<gt>").unwrap().as_slice(),
            &[KeyPress::char('>')]
        );
        assert_eq!(
            KeySequence::parse("<lt><gt>").unwrap().as_slice(),
            &[KeyPress::char('<'), KeyPress::char('>')]
        );
        assert_eq!(
            KeySequence::parse("<C-gt>").unwrap().as_slice(),
            &[KeyPress::new(KeyCode::Char('>'), KeyModifiers::CTRL)]
        );
        assert_eq!(
            KeySequence::parse("<M-gt>").unwrap().as_slice(),
            &[KeyPress::alt('>')]
        );
    }
}
