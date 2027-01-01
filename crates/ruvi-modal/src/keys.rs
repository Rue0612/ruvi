//! Key and paste input: sends each key to the handler of the current mode
//! and resolves pending keys when `timeoutlen` runs out.

use super::*;
use crate::insert_keys::insert_key;
use crate::more_keys::{multi_key, single_key, waits_for_more};
use crate::select_mode::select_single_key;

impl ModalEngine {
    /// Returns the remaining duration until the pending key sequence times out,
    /// or `None` if no key sequence is pending (allowing the event loop to stay idle at 0% CPU).
    #[must_use]
    pub fn pending_timeout(&self) -> Option<Duration> {
        if self.pending_keys.is_empty()
            || self.holds_pending_prefix()
            || self.doubled()
            || self.waits_like_vim()
        {
            return None;
        }
        let started = self.pending_started_at?;
        Some(self.timeoutlen.saturating_sub(started.elapsed()))
    }

    /// Flushes the pending key sequence when `timeoutlen` expires and returns any
    /// resolved fallback [`Action`]s.
    pub fn on_timeout(&mut self) -> Vec<Action> {
        if self.pending_keys.is_empty() {
            self.pending_started_at = None;
            return Vec::new();
        }

        let seq = std::mem::take(&mut self.pending_keys);
        self.pending_started_at = None;
        let count = self.count.take();

        let ctx = self
            .last_scope_ctx
            .clone()
            .unwrap_or_else(|| ScopeContext::new(BufferId(1)));
        let scopes = ctx.scopes_in_order(self.mode);

        if let Some(action) = self.registry.resolve_exact(&scopes, seq.as_slice()) {
            return vec![apply_count_to_action(action, count)];
        }

        match self.mode {
            Mode::Normal | Mode::Visual(_) | Mode::OperatorPending => {
                if seq.len() == 1 && !is_builtin_prefix(seq.as_slice()[0], self.mode) {
                    let mut c = count;
                    return single_key(
                        seq.as_slice()[0],
                        &mut self.mode,
                        &mut c,
                        &mut self.grammar,
                        self.macro_recorder.is_recording(),
                    );
                }
                if self.mode == Mode::OperatorPending {
                    self.grammar.clear();
                    self.mode = Mode::Normal;
                }
                Vec::new()
            }
            Mode::Insert => self.flush_pending_simple_keys(
                seq.as_slice(),
                &scopes,
                &ctx,
                builtin_insert_single_key,
            ),
            Mode::Select => {
                self.flush_pending_simple_keys(seq.as_slice(), &scopes, &ctx, select_single_key)
            }
            Mode::Command => self.flush_pending_simple_keys(
                seq.as_slice(),
                &scopes,
                &ctx,
                builtin_command_single_key,
            ),
        }
    }

    /// Translates a normalized [`KeyPress`] under `ctx` into zero or more [`Action`]s.
    pub fn handle_key(&mut self, key: KeyPress, ctx: &ScopeContext) -> Vec<Action> {
        let key = key.normalized();
        self.last_scope_ctx = Some(ctx.clone());

        if self.mode == Mode::Insert && !self.replaying_dot {
            self.active_insert_keys.push(key);
        }

        let actions = match self.mode {
            Mode::Normal | Mode::Visual(_) | Mode::OperatorPending => {
                self.handle_normal_key(key, ctx)
            }
            Mode::Insert => self.insert_mode_key(key, ctx),
            Mode::Select => self.handle_simple_mode_key(key, ctx, select_single_key),
            Mode::Command => self.command_mode_key(key, ctx),
        };
        let mut actions = self.take_surround_add_target(actions);
        if self.typing.normal_once.is_some() && !self.replaying_dot && !self.feeding_keys {
            actions.push(Action::InsertKey(InsertKey::Resume));
        }

        let is_stop_macro = actions.contains(&Action::StopMacroRecord);
        if self.macro_recorder.is_recording() && !is_stop_macro && !self.feeding_keys {
            self.macro_recorder.record_key(key);
        }
        actions
    }

    /// Handles bracketed-paste text by emitting an atomic [`Action::InsertPaste`] in Insert mode,
    /// or sanitized [`Action::CommandInput`] characters in Command mode.
    pub fn handle_paste(&mut self, text: String) -> Vec<Action> {
        match self.mode {
            Mode::Insert | Mode::Select => {
                if text.is_empty() {
                    Vec::new()
                } else if self.mode == Mode::Select {
                    let delete = Action::InsertKey(InsertKey::Selected(SelectKey::Delete));
                    vec![delete, Action::InsertPaste(text)]
                } else {
                    vec![Action::InsertPaste(text)]
                }
            }
            Mode::Command => text
                .chars()
                .filter(|&ch| ch != '\n' && ch != '\r' && !ch.is_control())
                .map(Action::CommandInput)
                .collect(),
            Mode::Normal | Mode::Visual(_) | Mode::OperatorPending => Vec::new(),
        }
    }

    #[expect(clippy::too_many_lines, reason = "legacy, see AGENTS.md rule 9")]
    pub(crate) fn handle_normal_key(&mut self, key: KeyPress, ctx: &ScopeContext) -> Vec<Action> {
        if self.pending_confirm.is_some() || self.pending_sub_confirm.is_some() {
            return vec![Action::ConfirmKey(key)];
        }

        // Literal-argument substates strictly bypass `KeymapRegistry` (SPEC §3.2).
        if let Some(lit) = self.literal_arg_for(key) {
            return resolve_literal_arg(
                lit,
                key,
                &mut self.mode,
                &mut self.count,
                &mut self.grammar,
                &mut self.status_message,
            );
        }

        let scopes = ctx.scopes_in_order(self.mode);

        if self.pending_keys.is_empty() {
            // Check numeric count digit before fallback (unless a higher-priority binding exists).
            if let Some(digit) = count_digit_for(key, self.count.is_some())
                && matches!(
                    resolve_registry_step(&self.registry, &scopes, &[key]),
                    KeyResolution::Unmatched
                )
            {
                let next = self
                    .count
                    .unwrap_or(0)
                    .saturating_mul(10)
                    .saturating_add(digit);
                self.count = Some(next.min(1_000_000));
                return Vec::new();
            }

            match resolve_registry_step(&self.registry, &scopes, &[key]) {
                KeyResolution::Exact(action) => {
                    let count = self.count.take();
                    self.grammar.clear();
                    return vec![apply_count_to_action(action, count)];
                }
                KeyResolution::Pending => {
                    self.pending_keys.push(key);
                    self.pending_started_at = Some(Instant::now());
                    return Vec::new();
                }
                KeyResolution::Unmatched => {
                    if is_builtin_prefix(key, self.mode) || self.is_surround_prefix(key) {
                        self.pending_keys.push(key);
                        self.pending_started_at = Some(Instant::now());
                        return Vec::new();
                    }
                    if let Some(actions) = self.repeat_substitute_keys(&[key]) {
                        return actions;
                    }
                    return single_key(
                        key,
                        &mut self.mode,
                        &mut self.count,
                        &mut self.grammar,
                        self.macro_recorder.is_recording(),
                    );
                }
            }
        }

        // With key hints on, `<BS>` steps back out of a held prefix.
        if key == KeyPress::new(KeyCode::Backspace, KeyModifiers::NONE)
            && self.holds_pending_prefix()
        {
            self.pending_keys.0.pop();
            if self.pending_keys.is_empty() {
                self.pending_started_at = None;
            }
            return Vec::new();
        }

        // Pending buffer is non-empty: try extending it with `key`.
        let mut candidate = self.pending_keys.clone();
        candidate.push(key);

        match resolve_registry_step(&self.registry, &scopes, candidate.as_slice()) {
            KeyResolution::Exact(action) => {
                self.pending_keys.clear();
                self.pending_started_at = None;
                let count = self.count.take();
                self.grammar.clear();
                vec![apply_count_to_action(action, count)]
            }
            KeyResolution::Pending => {
                self.pending_keys = candidate;
                self.pending_started_at = Some(Instant::now());
                Vec::new()
            }
            KeyResolution::Unmatched => {
                if let Some(actions) = self.repeat_substitute_keys(candidate.as_slice()) {
                    self.pending_keys.clear();
                    self.pending_started_at = None;
                    return actions;
                }
                if let Some(actions) = multi_key(
                    candidate.as_slice(),
                    &mut self.mode,
                    &mut self.count,
                    &mut self.grammar,
                ) {
                    self.pending_keys.clear();
                    self.pending_started_at = None;
                    return actions;
                }

                if waits_for_more(candidate.as_slice()) {
                    self.pending_keys = candidate;
                    return Vec::new();
                }

                // Flush an exact prefix from the prior pending buffer if one exists,
                // then re-process the trailing key(s).
                let prev = std::mem::take(&mut self.pending_keys);
                self.pending_started_at = None;
                let count = self.count.take();

                let mut actions = Vec::new();
                if let Some((prefix_len, exact_action)) =
                    longest_exact_prefix(&self.registry, &scopes, prev.as_slice())
                {
                    actions.push(apply_count_to_action(exact_action, count));
                    for &rem in &prev.as_slice()[prefix_len..] {
                        actions.extend(self.handle_normal_key(rem, ctx));
                    }
                    actions.extend(self.handle_normal_key(key, ctx));
                    return actions;
                }

                let leader = self.registry.leaders().leader;
                let first = prev.as_slice()[0];
                if prev.len() == 1 && first != leader && !is_builtin_prefix(first, self.mode) {
                    let surround_s = self.is_surround_prefix(first);
                    let mut c = count;
                    actions.extend(single_key(
                        first,
                        &mut self.mode,
                        &mut c,
                        &mut self.grammar,
                        self.macro_recorder.is_recording(),
                    ));
                    if surround_s {
                        // `s` enters Insert mode when it runs, so `key` must wait for it.
                        actions.push(Action::FeedKeys(vec![key]));
                    } else {
                        actions.extend(self.handle_normal_key(key, ctx));
                    }
                    return actions;
                }

                // If `<Esc>` was pressed to abort a pending sequence, drop both.
                if key == KeyPress::new(KeyCode::Esc, KeyModifiers::NONE) {
                    if self.mode == Mode::OperatorPending {
                        self.grammar.clear();
                        self.mode = Mode::Normal;
                    }
                    return Vec::new();
                }

                self.drop_unknown_keys(&candidate);
                Vec::new()
            }
        }
    }

    /// A key in Insert mode: what a `<C-r>` or `<C-v>` before it waits for, or
    /// a key of its own.
    pub(crate) fn insert_mode_key(&mut self, key: KeyPress, ctx: &ScopeContext) -> Vec<Action> {
        match self.typing.prefix.take() {
            Some(prefix) => self.complete_insert_prefix(prefix, key, ctx),
            None => self.handle_simple_mode_key(key, ctx, builtin_insert_single_key),
        }
    }

    /// A key in the command line: what a `<C-v>` before it waits for, or a key
    /// of its own.
    pub(crate) fn command_mode_key(&mut self, key: KeyPress, ctx: &ScopeContext) -> Vec<Action> {
        match self.typing.prefix.take() {
            Some(prefix) => self.complete_insert_prefix(prefix, key, ctx),
            None => self.handle_simple_mode_key(key, ctx, builtin_command_single_key),
        }
    }

    fn handle_simple_mode_key(
        &mut self,
        key: KeyPress,
        ctx: &ScopeContext,
        fallback: fn(KeyPress) -> Option<Action>,
    ) -> Vec<Action> {
        let scopes = ctx.scopes_in_order(self.mode);

        if self.pending_keys.is_empty() {
            match self.registry.resolve(&scopes, &[key]) {
                KeyResolution::Exact(action) => return vec![action],
                KeyResolution::Pending => {
                    self.pending_keys.push(key);
                    self.pending_started_at = Some(Instant::now());
                    return Vec::new();
                }
                KeyResolution::Unmatched => {
                    return fallback(key).into_iter().collect();
                }
            }
        }

        let mut candidate = self.pending_keys.clone();
        candidate.push(key);

        match self.registry.resolve(&scopes, candidate.as_slice()) {
            KeyResolution::Exact(action) => {
                self.pending_keys.clear();
                self.pending_started_at = None;
                vec![action]
            }
            KeyResolution::Pending => {
                self.pending_keys = candidate;
                self.pending_started_at = Some(Instant::now());
                Vec::new()
            }
            KeyResolution::Unmatched => {
                let prev = std::mem::take(&mut self.pending_keys);
                self.pending_started_at = None;

                let mut actions =
                    self.flush_pending_simple_keys(prev.as_slice(), &scopes, ctx, fallback);
                actions.extend(self.handle_simple_mode_key(key, ctx, fallback));
                actions
            }
        }
    }

    fn flush_pending_simple_keys(
        &mut self,
        pending: &[KeyPress],
        scopes: &[KeyScope],
        ctx: &ScopeContext,
        fallback: fn(KeyPress) -> Option<Action>,
    ) -> Vec<Action> {
        let mut actions = Vec::new();
        if let Some((prefix_len, exact_action)) =
            longest_exact_prefix(&self.registry, scopes, pending)
        {
            actions.push(exact_action);
            for &rem in &pending[prefix_len..] {
                actions.extend(self.handle_simple_mode_key(rem, ctx, fallback));
            }
            return actions;
        }

        if let Some((&first, rest)) = pending.split_first() {
            if let Some(action) = fallback(first) {
                actions.push(action);
            }
            for &rem in rest {
                actions.extend(self.handle_simple_mode_key(rem, ctx, fallback));
            }
        }
        actions
    }
}

pub(crate) fn builtin_insert_single_key(key: KeyPress) -> Option<Action> {
    match key.code {
        KeyCode::Esc => Some(Action::ExitInsert),
        KeyCode::Char('[') if key.modifiers == KeyModifiers::CTRL => Some(Action::ExitInsert),
        KeyCode::Backspace if !key.modifiers.ctrl && !key.modifiers.alt => Some(Action::Backspace),
        KeyCode::Enter if !key.modifiers.ctrl && !key.modifiers.alt => Some(Action::Newline),
        KeyCode::Tab if !key.modifiers.ctrl && !key.modifiers.alt => Some(Action::InsertChar('\t')),
        KeyCode::Left if key.modifiers.is_empty() => Some(Action::MoveLeft(1)),
        KeyCode::Down if key.modifiers.is_empty() => Some(Action::MoveDown(1)),
        KeyCode::Up if key.modifiers.is_empty() => Some(Action::MoveUp(1)),
        KeyCode::Right if key.modifiers.is_empty() => Some(Action::MoveRight(1)),
        KeyCode::Char(ch) if !key.modifiers.ctrl && !key.modifiers.alt && !ch.is_control() => {
            Some(Action::InsertChar(ch))
        }
        _ => insert_key(key),
    }
}

pub(crate) fn builtin_command_single_key(key: KeyPress) -> Option<Action> {
    match key.code {
        KeyCode::Esc => Some(Action::CancelCommand),
        KeyCode::Char('c') if key.modifiers == KeyModifiers::CTRL => Some(Action::CancelCommand),
        KeyCode::Enter if !key.modifiers.ctrl && !key.modifiers.alt => Some(Action::SubmitCommand),
        KeyCode::Backspace if !key.modifiers.ctrl && !key.modifiers.alt => {
            Some(Action::CommandBackspace)
        }
        KeyCode::Up if !key.modifiers.ctrl && !key.modifiers.alt => {
            Some(Action::CommandHistory { older: true })
        }
        KeyCode::Down if !key.modifiers.ctrl && !key.modifiers.alt => {
            Some(Action::CommandHistory { older: false })
        }
        KeyCode::Tab if !key.modifiers.ctrl && !key.modifiers.alt => {
            Some(Action::CommandComplete {
                next: true,
                history_fallback: false,
            })
        }
        KeyCode::BackTab if !key.modifiers.ctrl && !key.modifiers.alt => {
            Some(Action::CommandComplete {
                next: false,
                history_fallback: false,
            })
        }
        KeyCode::Char('n') if key.modifiers == KeyModifiers::CTRL => {
            Some(Action::CommandComplete {
                next: true,
                history_fallback: true,
            })
        }
        KeyCode::Char('p') if key.modifiers == KeyModifiers::CTRL => {
            Some(Action::CommandComplete {
                next: false,
                history_fallback: true,
            })
        }
        KeyCode::Char('e') if key.modifiers == KeyModifiers::CTRL => {
            Some(Action::CommandCompleteDismiss)
        }
        KeyCode::Char('v' | 'q') if key.modifiers == KeyModifiers::CTRL => {
            Some(Action::InsertKey(InsertKey::Prefix(InsertPrefix::Literal)))
        }
        KeyCode::Char(ch) if !key.modifiers.ctrl && !key.modifiers.alt && !ch.is_control() => {
            Some(Action::CommandInput(ch))
        }
        _ => None,
    }
}

pub(crate) fn normalize_paste_newlines(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\r' {
            if chars.peek() == Some(&'\n') {
                let _ = chars.next();
            }
            out.push('\n');
        } else {
            out.push(ch);
        }
    }
    out
}

#[cfg(test)]
#[path = "keys_tests.rs"]
mod tests;
