//! Keys, mouse, ownership, and lifecycle of the standard choice dialog
//! ([`ruvi_core::overlays::DialogSnapshot`]).
//!
//! The keys are the ones the code action menu reads: `j` / `k`, the arrows,
//! `<C-n>` / `<C-p>` and `<Tab>` / `<S-Tab>` move, `<CR>` chooses, a number
//! picks that answer, an answer's shortcut letter picks it, and `<Esc>`,
//! `q` or `<C-c>` cancel. The mouse wheel moves and a click on an answer
//! picks it. A question longer than the screen is read line by line with the
//! keys that move, and only cancelling answers it before its last line.

use ruvi_core::overlays::{DialogInput, DialogOutcome, DialogSnapshot};
use ruvi_modal::{KeyCode, KeyPress};
use ruvi_tui::ui::{MouseButton, MouseEvent, MouseKind, dialog_hit_test};

use crate::external_plugins::confirm::{
    ActivePluginConfirm, ConfirmQueue, ConfirmReply, ConfirmToken, DroppedConfirms,
};
use crate::*;

/// Decimal radix for single-digit choice keys (`'1'..='9'`).
const CHOICE_DIGIT_RADIX: u32 = 10;

/// Marker identifying an active language server workspace trust prompt.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct LspTrustPrompt;

/// Owner of the currently displayed [`DialogSnapshot`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum DialogOwner {
    /// Language server workspace trust prompt (`LspSync::answer_trust`).
    LspTrust(LspTrustPrompt),
    /// External plugin `ui/confirm` prompt (`ConfirmQueue`).
    PluginConfirm(ActivePluginConfirm),
    /// "Accept file" in a plugin review, before accepting changes the user
    /// never opened (decision 0031).
    ReviewAcceptFile(super::review::AcceptFileTarget),
    /// Applying the review with this id, when a file it writes can run on
    /// its own (decision 0038).
    ReviewFinish(u64),
}

/// How the user answered a dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DialogResolution {
    /// The user explicitly picked choice `index` (Enter, shortcut, number, or
    /// mouse click).
    Chosen(usize),
    /// The user cancelled (`<Esc>`, `q`, or `<C-c>`). `fallback_choice` is the
    /// dialog snapshot's cancel index for owners that map cancel to a choice
    /// (such as LSP trust).
    Cancelled { fallback_choice: usize },
}

impl DialogResolution {
    /// Choice index for owners (like LSP trust) that map cancel to a choice.
    #[must_use]
    pub(crate) const fn lsp_choice(self) -> usize {
        match self {
            Self::Chosen(index) => index,
            Self::Cancelled { fallback_choice } => fallback_choice,
        }
    }
}

/// Outcome of feeding a [`DialogInput`] into [`DialogState`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum DialogAction {
    /// Dialog remains open; `changed` is `true` if the selection moved.
    StillOpen { changed: bool },
    /// Dialog closed and produced an answer for its owner.
    Resolved {
        owner: DialogOwner,
        resolution: DialogResolution,
    },
}

/// Tracks ownership of the editor's single modal choice dialog.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct DialogState {
    owner: Option<DialogOwner>,
}

impl DialogState {
    /// Creates an empty dialog state (no open dialog).
    #[must_use]
    pub(crate) const fn new() -> Self {
        Self { owner: None }
    }

    /// Whether a dialog is currently open.
    #[must_use]
    pub(crate) const fn is_open(&self) -> bool {
        self.owner.is_some()
    }

    #[cfg(test)]
    /// Current dialog owner, if any.
    #[must_use]
    pub(crate) const fn owner(&self) -> Option<&DialogOwner> {
        self.owner.as_ref()
    }

    /// Opens an LSP workspace trust dialog if no dialog is currently open.
    pub(crate) fn open_lsp_trust(
        &mut self,
        editor: &mut EditorState,
        dialog: DialogSnapshot,
    ) -> bool {
        if self.is_open() || editor.dialog().is_some() {
            return false;
        }
        self.owner = Some(DialogOwner::LspTrust(LspTrustPrompt));
        editor.set_dialog(Some(dialog));
        true
    }

    /// Opens a plugin `ui/confirm` dialog if no dialog is currently open.
    pub(crate) fn open_plugin_confirm(
        &mut self,
        editor: &mut EditorState,
        active: ActivePluginConfirm,
        dialog: DialogSnapshot,
    ) -> bool {
        if self.is_open() || editor.dialog().is_some() {
            return false;
        }
        self.owner = Some(DialogOwner::PluginConfirm(active));
        editor.set_dialog(Some(dialog));
        true
    }

    /// Opens a review's question, owned by `owner`, if no dialog is open.
    pub(crate) fn open_review_question(
        &mut self,
        editor: &mut EditorState,
        owner: DialogOwner,
        dialog: DialogSnapshot,
    ) -> bool {
        if self.is_open() || editor.dialog().is_some() {
            return false;
        }
        self.owner = Some(owner);
        editor.set_dialog(Some(dialog));
        true
    }

    /// Whether the open dialog is a review's question.
    #[must_use]
    pub(crate) const fn is_review_question(&self) -> bool {
        matches!(
            self.owner,
            Some(DialogOwner::ReviewAcceptFile(_) | DialogOwner::ReviewFinish(_))
        )
    }

    /// Presents the next queued plugin confirm dialog if no dialog is open.
    pub(crate) fn try_present_confirm<R>(
        &mut self,
        editor: &mut EditorState,
        queue: &mut ConfirmQueue<R>,
    ) -> bool {
        if self.is_open() || editor.dialog().is_some() {
            return false;
        }
        let Some((active, snapshot)) = queue.activate_next() else {
            return false;
        };
        self.open_plugin_confirm(editor, active, snapshot)
    }

    /// Closes the active dialog if it belongs to `plugin`.
    pub(crate) fn close_if_plugin(&mut self, editor: &mut EditorState, plugin: &str) -> bool {
        let matches_plugin = matches!(
            &self.owner,
            Some(DialogOwner::PluginConfirm(active)) if active.plugin == plugin
        );
        if matches_plugin {
            self.owner = None;
            editor.set_dialog(None);
            return true;
        }
        false
    }

    /// Drops all active and queued confirmations belonging to `plugin`,
    /// closing the active dialog if `plugin` owns it.
    pub(crate) fn drop_plugin<R>(
        &mut self,
        editor: &mut EditorState,
        queue: &mut ConfirmQueue<R>,
        plugin: &str,
    ) -> DroppedConfirms<R> {
        let dropped = queue.drop_plugin(plugin);
        if dropped.active_dropped {
            self.close_if_plugin(editor, plugin);
        }
        dropped
    }

    /// Feeds `input` into the open dialog and returns whether it stayed open
    /// or resolved for its owner.
    pub(crate) fn feed_input(
        &mut self,
        input: DialogInput,
        editor: &mut EditorState,
    ) -> Option<DialogAction> {
        let Some(dialog) = editor.dialog_mut() else {
            self.owner = None;
            return None;
        };
        if input == DialogInput::Cancel {
            let fallback_choice = dialog.cancel;
            editor.set_dialog(None);
            let owner = self
                .owner
                .take()
                .unwrap_or(DialogOwner::LspTrust(LspTrustPrompt));
            return Some(DialogAction::Resolved {
                owner,
                resolution: DialogResolution::Cancelled { fallback_choice },
            });
        }
        let before = dialog.clone();
        match dialog.input(input) {
            DialogOutcome::Open => Some(DialogAction::StillOpen {
                changed: *dialog != before,
            }),
            DialogOutcome::Chosen(index) => {
                editor.set_dialog(None);
                let owner = self
                    .owner
                    .take()
                    .unwrap_or(DialogOwner::LspTrust(LspTrustPrompt));
                Some(DialogAction::Resolved {
                    owner,
                    resolution: DialogResolution::Chosen(index),
                })
            }
        }
    }
}

/// Applies a [`DialogResolution`] for a plugin confirm dialog to `queue`.
pub(crate) fn apply_confirm_resolution<R>(
    queue: &mut ConfirmQueue<R>,
    token: ConfirmToken,
    resolution: DialogResolution,
) -> Option<ConfirmReply<R>> {
    match resolution {
        DialogResolution::Chosen(index) => queue.resolve_choice(token, index),
        DialogResolution::Cancelled { .. } => queue.resolve_cancel(token),
    }
}

/// Feeds `input` to the open dialog owned by `dialog_state`, routing LSP trust
/// answers to `lsp` and plugin confirm answers to `confirms`.
///
/// Returns `(needs_redraw, completed_plugin_confirm)`.
pub(crate) fn feed_with_state<R>(
    input: DialogInput,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    lsp: Option<&mut crate::lsp::sync::LspSync>,
    dialog_state: &mut DialogState,
    confirms: &mut ConfirmQueue<R>,
) -> (bool, Option<ConfirmReply<R>>) {
    match dialog_state.feed_input(input, editor) {
        None => (false, None),
        Some(DialogAction::StillOpen { changed }) => (changed, None),
        Some(DialogAction::Resolved { owner, resolution }) => match owner {
            DialogOwner::LspTrust(_) => {
                if let Some(message) = lsp.and_then(|s| s.answer_trust(resolution.lsp_choice())) {
                    modal.set_status_message(Some(message));
                }
                (true, None)
            }
            DialogOwner::PluginConfirm(active) => {
                let reply = apply_confirm_resolution(confirms, active.token, resolution);
                (true, reply)
            }
            // Answered in `feed`, which owns the review.
            DialogOwner::ReviewAcceptFile(_) | DialogOwner::ReviewFinish(_) => (true, None),
        },
    }
}

/// Decodes a key for the dialog. `None` for keys it ignores; the dialog
/// still swallows them, because it blocks the editor while it is open.
pub(crate) fn input_for_key(key: KeyPress) -> Option<DialogInput> {
    let ctrl = key.modifiers.ctrl;
    let plain = !ctrl && !key.modifiers.alt;
    Some(match key.code {
        KeyCode::Down | KeyCode::Tab => DialogInput::Next,
        KeyCode::Up | KeyCode::BackTab => DialogInput::Prev,
        KeyCode::Char('n') if ctrl => DialogInput::Next,
        KeyCode::Char('p') if ctrl => DialogInput::Prev,
        KeyCode::Char('c') if ctrl => DialogInput::Cancel,
        KeyCode::Enter => DialogInput::Confirm,
        KeyCode::Esc => DialogInput::Cancel,
        KeyCode::Char('j') if plain => DialogInput::Next,
        KeyCode::Char('k') if plain => DialogInput::Prev,
        KeyCode::Char('q') if plain => DialogInput::Cancel,
        KeyCode::Char(digit @ '1'..='9') if plain => {
            let number = digit.to_digit(CHOICE_DIGIT_RADIX)? as usize;
            DialogInput::Pick(number - 1)
        }
        KeyCode::Char(letter) if plain => DialogInput::Shortcut(letter),
        _ => return None,
    })
}

/// Decodes a mouse event for the dialog on a `cols` x `rows` screen.
pub(crate) fn input_for_mouse(
    dialog: &DialogSnapshot,
    mouse: MouseEvent,
    cols: u16,
    rows: u16,
) -> Option<DialogInput> {
    match mouse.kind {
        MouseKind::ScrollDown => Some(DialogInput::Next),
        MouseKind::ScrollUp => Some(DialogInput::Prev),
        MouseKind::Down(MouseButton::Left) => {
            dialog_hit_test(dialog, cols, rows, mouse.row, mouse.column).map(DialogInput::Pick)
        }
        _ => None,
    }
}

/// Feeds `input` to the open dialog. When it is answered, closes it and
/// hands the answer to its owner (the language server trust question or a
/// plugin's `ui/confirm`). Returns whether the screen changed.
pub(crate) fn feed(
    input: DialogInput,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    services: &mut RuntimeServices,
) -> bool {
    if services.dialog.is_review_question() {
        return match services.dialog.feed_input(input, editor) {
            None => false,
            Some(DialogAction::StillOpen { changed }) => changed,
            Some(DialogAction::Resolved { owner, resolution }) => {
                match owner {
                    DialogOwner::ReviewAcceptFile(target) => {
                        super::review::answer_accept_file(target, resolution, services);
                    }
                    DialogOwner::ReviewFinish(review) => {
                        super::review::answer_finish(review, resolution, editor, modal, services);
                    }
                    DialogOwner::LspTrust(_) | DialogOwner::PluginConfirm(_) => {}
                }
                true
            }
        };
    }
    let mut no_confirms = ConfirmQueue::new();
    let confirms = services
        .externals
        .as_mut()
        .map_or(&mut no_confirms, |ext| &mut ext.plugin_ui_mut().confirms);
    let (redraw, reply) = feed_with_state(
        input,
        editor,
        modal,
        services.lsp.as_mut(),
        &mut services.dialog,
        confirms,
    );
    if let Some(reply) = reply {
        reply.respond();
    }
    redraw
}

/// Records the open dialog as drawn on a big screen, where its question
/// fits, so a test can answer it without a frontend.
#[cfg(test)]
pub(crate) fn draw_for_test(editor: &mut EditorState) {
    let dialog = editor.dialog_mut().expect("a dialog is open");
    let window = ruvi_tui::ui::dialog_window(dialog, 100, 30).expect("the dialog fits");
    dialog.shown(window);
}

#[cfg(test)]
mod tests {
    use super::*;
    use ruvi_core::overlays::DialogChoice;
    use ruvi_modal::KeyModifiers;

    fn press(code: KeyCode) -> KeyPress {
        KeyPress::new(code, KeyModifiers::default())
    }

    fn ctrl(c: char) -> KeyPress {
        KeyPress::new(
            KeyCode::Char(c),
            KeyModifiers {
                ctrl: true,
                ..KeyModifiers::default()
            },
        )
    }

    fn trust_dialog() -> DialogSnapshot {
        DialogSnapshot::new(
            "Trust this folder?",
            vec!["Allow rust-analyzer?".into()],
            vec![
                DialogChoice::new("Trust", Some('y')),
                DialogChoice::new("Not now", Some('n')),
            ],
            1,
        )
    }

    #[test]
    fn keys_move_choose_pick_and_cancel() {
        let cases = [
            (press(KeyCode::Char('j')), Some(DialogInput::Next)),
            (press(KeyCode::Down), Some(DialogInput::Next)),
            (ctrl('n'), Some(DialogInput::Next)),
            (press(KeyCode::Tab), Some(DialogInput::Next)),
            (press(KeyCode::Char('k')), Some(DialogInput::Prev)),
            (press(KeyCode::Up), Some(DialogInput::Prev)),
            (ctrl('p'), Some(DialogInput::Prev)),
            (press(KeyCode::BackTab), Some(DialogInput::Prev)),
            (press(KeyCode::Enter), Some(DialogInput::Confirm)),
            (press(KeyCode::Esc), Some(DialogInput::Cancel)),
            (press(KeyCode::Char('q')), Some(DialogInput::Cancel)),
            (ctrl('c'), Some(DialogInput::Cancel)),
            (press(KeyCode::Char('2')), Some(DialogInput::Pick(1))),
            (press(KeyCode::Char('y')), Some(DialogInput::Shortcut('y'))),
            (press(KeyCode::Left), None),
            (ctrl('x'), None),
        ];
        for (key, want) in cases {
            assert_eq!(input_for_key(key), want, "{key:?}");
        }
    }

    #[test]
    fn dialog_state_tracks_lsp_trust_choose_and_cancel() {
        let mut editor = EditorState::new();
        let mut state = DialogState::new();
        assert!(!state.is_open());

        assert!(state.open_lsp_trust(&mut editor, trust_dialog()));
        assert!(state.is_open());
        assert_eq!(state.owner(), Some(&DialogOwner::LspTrust(LspTrustPrompt)));
        // Opening another dialog while one is active is refused.
        assert!(!state.open_lsp_trust(&mut editor, trust_dialog()));

        // A question that was not drawn takes no answer.
        assert_eq!(
            state.feed_input(DialogInput::Confirm, &mut editor),
            Some(DialogAction::StillOpen { changed: false })
        );
        draw_for_test(&mut editor);

        // Moving selection keeps it open.
        assert_eq!(
            state.feed_input(DialogInput::Next, &mut editor),
            Some(DialogAction::StillOpen { changed: true })
        );
        // Pressing Enter picks index 1.
        assert_eq!(
            state.feed_input(DialogInput::Confirm, &mut editor),
            Some(DialogAction::Resolved {
                owner: DialogOwner::LspTrust(LspTrustPrompt),
                resolution: DialogResolution::Chosen(1),
            })
        );
        assert!(!state.is_open());
        assert!(editor.dialog().is_none());

        // Re-open and cancel via Esc -> maps to LSP trust fallback choice (1).
        assert!(state.open_lsp_trust(&mut editor, trust_dialog()));
        let action = state.feed_input(DialogInput::Cancel, &mut editor).unwrap();
        assert_eq!(
            action,
            DialogAction::Resolved {
                owner: DialogOwner::LspTrust(LspTrustPrompt),
                resolution: DialogResolution::Cancelled { fallback_choice: 1 },
            }
        );
        if let DialogAction::Resolved { resolution, .. } = action {
            assert_eq!(resolution.lsp_choice(), 1);
        }
    }
}
