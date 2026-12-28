//! Keys, mouse, ownership, and lifecycle of the standard choice dialog
//! ([`ruvi_core::overlays::DialogSnapshot`]).
//!
//! The keys are the ones the code action menu reads: `j` / `k`, the arrows,
//! `<C-n>` / `<C-p>` and `<Tab>` / `<S-Tab>` move, `<CR>` chooses, an
//! answer's shortcut letter picks it (the yes has the approve key), and
//! `<Esc>`, `q` or `<C-c>` cancel. Numbers pick nothing. The mouse wheel moves and a click on an answer
//! picks it. A question longer than the screen is read line by line with the
//! keys that move, and only cancelling answers it before its last line.

use ruvi_core::overlays::{DialogInput, DialogOutcome, DialogSnapshot};
use ruvi_core::sandbox::Unsandboxed;
use ruvi_modal::{KeyCode, KeyPress};
use ruvi_tui::ui::{MouseButton, MouseEvent, MouseKind, dialog_hit_test};

use crate::external_plugins::confirm::{
    ActivePluginConfirm, ConfirmQueue, ConfirmReply, ConfirmToken, DroppedConfirms,
};
use crate::external_plugins::pull_read::ReadingEnd;
use crate::*;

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
    /// External plugin `packages/run` confirmation (`PackageBridge`).
    PackageConfirm,
    /// "Accept file" in a plugin review, before accepting changes the user
    /// never opened (decision 0031).
    ReviewAcceptFile(super::review::AcceptFileTarget),
    /// How a review ends: applied, sent as a pull request, or not yet
    /// (decisions 0038 and 0086).
    ReviewFinish(super::review_pull::FinishTarget),
    /// What the user thinks of a pull request they read (decision 0090).
    ReadingEnd(Box<ReadingEnd>),
    /// A recovery copy an earlier session left (decision 0043).
    Recovery,
    /// Writing over a file that changed on disk since it was read.
    Overwrite,
    /// Closing a file, or quitting, with unsaved changes. `can_save` says the
    /// question offered to save them.
    SaveChanges { can_save: bool },
    /// First-run consent prompt to enable `ruvi-home` without a sandbox on
    /// macOS/Windows (decision 0006 & decision 0019).
    UnsandboxedHome(Unsandboxed),
}

/// How the user answered a dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DialogResolution {
    /// The user explicitly picked choice `index` (Enter, shortcut, or mouse
    /// click).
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
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DialogState {
    owner: Option<DialogOwner>,
    /// The key that says yes (`[keymaps.dialog]`).
    pub(crate) approve_key: char,
    /// An answer the event loop still has to run.
    pub(crate) answered: Option<Action>,
}

impl Default for DialogState {
    fn default() -> Self {
        Self::new(crate::config::DEFAULT_APPROVE_KEY)
    }
}

impl DialogState {
    /// Creates an empty dialog state (no open dialog).
    #[must_use]
    pub(crate) const fn new(approve_key: char) -> Self {
        Self {
            owner: None,
            approve_key,
            answered: None,
        }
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
        self.open_host_question(editor, DialogOwner::LspTrust(LspTrustPrompt), dialog)
    }

    /// Opens a plugin `ui/confirm` dialog if no dialog is currently open.
    pub(crate) fn open_plugin_confirm(
        &mut self,
        editor: &mut EditorState,
        active: ActivePluginConfirm,
        dialog: DialogSnapshot,
    ) -> bool {
        self.open_host_question(editor, DialogOwner::PluginConfirm(active), dialog)
    }

    /// Opens a package confirmation dialog if no dialog is currently open.
    pub(crate) fn open_package_confirm(
        &mut self,
        editor: &mut EditorState,
        dialog: DialogSnapshot,
    ) -> bool {
        self.open_host_question(editor, DialogOwner::PackageConfirm, dialog)
    }

    /// Whether the open dialog is a package confirmation.
    #[must_use]
    pub(crate) const fn is_package_confirm(&self) -> bool {
        matches!(self.owner, Some(DialogOwner::PackageConfirm))
    }

    /// Opens one of Ruvi's own questions, owned by `owner`, if no dialog is open.
    pub(crate) fn open_host_question(
        &mut self,
        editor: &mut EditorState,
        owner: DialogOwner,
        mut dialog: DialogSnapshot,
    ) -> bool {
        if self.is_open() || editor.dialog().is_some() {
            return false;
        }
        dialog.bind_approve(self.approve_key);
        self.owner = Some(owner);
        editor.set_dialog(Some(dialog));
        true
    }

    /// Opens a first-run unsandboxed home consent dialog if no dialog is open.
    pub(crate) fn open_unsandboxed_home(
        &mut self,
        editor: &mut EditorState,
        os: Unsandboxed,
        dialog: DialogSnapshot,
    ) -> bool {
        self.open_host_question(editor, DialogOwner::UnsandboxedHome(os), dialog)
    }

    /// Dismisses an open first-run unsandboxed home dialog if the user has
    /// started working (editing, opening a file, or entering Insert mode).
    pub(crate) fn dismiss_unsandboxed_home_if_working(
        &mut self,
        editor: &mut EditorState,
        modal: &ModalEngine,
    ) -> bool {
        if matches!(self.owner, Some(DialogOwner::UnsandboxedHome(_)))
            && super::plugin_ui::is_working(editor, modal)
        {
            self.owner = None;
            editor.set_dialog(None);
            return true;
        }
        false
    }

    /// Whether the open dialog is handled directly in `feed` (reviews,
    /// recovery copies or first-run unsandboxed home consent).
    #[must_use]
    pub(crate) const fn is_host_question(&self) -> bool {
        matches!(
            self.owner,
            Some(
                DialogOwner::ReviewAcceptFile(_)
                    | DialogOwner::ReviewFinish(_)
                    | DialogOwner::ReadingEnd(_)
                    | DialogOwner::Recovery
                    | DialogOwner::Overwrite
                    | DialogOwner::SaveChanges { .. }
                    | DialogOwner::UnsandboxedHome(_)
            )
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
            // Answered in `feed`, which owns the package bridge, reviews, and host config.
            DialogOwner::PackageConfirm
            | DialogOwner::ReviewAcceptFile(_)
            | DialogOwner::ReviewFinish(_)
            | DialogOwner::ReadingEnd(_)
            | DialogOwner::Recovery
            | DialogOwner::Overwrite
            | DialogOwner::SaveChanges { .. }
            | DialogOwner::UnsandboxedHome(_) => (true, None),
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
    config: &mut RuviConfig,
    services: &mut RuntimeServices,
) -> bool {
    if services.dialog.is_host_question() {
        return match services.dialog.feed_input(input, editor) {
            None => false,
            Some(DialogAction::StillOpen { changed }) => changed,
            Some(DialogAction::Resolved { owner, resolution }) => {
                match owner {
                    DialogOwner::ReviewAcceptFile(target) => {
                        super::review::answer_accept_file(target, resolution, modal, services);
                    }
                    DialogOwner::ReviewFinish(target) => {
                        super::review::answer_finish(
                            target, resolution, editor, modal, services, config,
                        );
                    }
                    DialogOwner::ReadingEnd(end) => {
                        super::pull_read::answer_end(&end, resolution, editor, modal, config);
                    }
                    DialogOwner::Recovery => {
                        super::recovery::answer(resolution, editor, modal, services);
                    }
                    DialogOwner::Overwrite => {
                        let more = modal.overwrite_has_more(editor);
                        services.dialog.answered = Some(super::overwrite::answer(resolution, more));
                    }
                    DialogOwner::SaveChanges { can_save } => {
                        let answer = super::save_question::answer(resolution, can_save);
                        services.dialog.answered = Some(answer);
                    }
                    DialogOwner::UnsandboxedHome(os) => {
                        super::unsandboxed_home::answer(
                            os, resolution, editor, modal, config, services,
                        );
                    }
                    DialogOwner::LspTrust(_)
                    | DialogOwner::PluginConfirm(_)
                    | DialogOwner::PackageConfirm => {}
                }
                true
            }
        };
    }
    if services.dialog.is_package_confirm() {
        return match services.dialog.feed_input(input, editor) {
            None => false,
            Some(DialogAction::StillOpen { changed }) => changed,
            Some(DialogAction::Resolved { resolution, .. }) => {
                let allow = resolution
                    == DialogResolution::Chosen(crate::external_plugins::packages::ALLOW_CHOICE);
                if let Some(message) = services
                    .externals
                    .as_mut()
                    .and_then(|ext| ext.answer_package_dialog(allow))
                {
                    modal.set_status_message(Some(message));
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
    if let Some((ext, reply)) = services.externals.as_mut().zip(reply) {
        ext.plugin_ui().answer(reply);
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
#[path = "dialog_tests.rs"]
mod tests;
