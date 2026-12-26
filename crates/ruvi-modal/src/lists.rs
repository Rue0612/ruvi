//! Going to the entries of the quickfix and location lists.

use super::*;

impl ModalEngine {
    /// Goes to the entry `pick` selects in the location list in use.
    pub(crate) fn jump_in_loclist(
        editor: &mut EditorState,
        pick: impl FnOnce(&mut QuickfixList) -> Option<QuickfixEntry>,
    ) -> Result<DispatchOutcome, ModalError> {
        let owner = editor.loclist_window();
        let entry = editor
            .loclist_mut(owner)
            .and_then(pick)
            .ok_or(ModalError::NoQuickfixEntry)?;
        if editor.active_window().qf_kind.is_some() {
            editor.focus_window(owner);
        }
        editor.jump_to_loclist_entry(owner, &entry)?;
        Ok(DispatchOutcome::Continue)
    }

    pub(crate) fn jump_qf_from_ex(
        editor: &mut EditorState,
        _kind: QfWindowKind,
        entry: &ruvi_core::quickfix::QuickfixEntry,
    ) -> Result<(), ModalError> {
        if editor.active_window().qf_kind.is_some() {
            let qf_win_id = editor.active_window_id();
            let origin = editor.active_window().qf_origin_window;
            let active_tab_wids = editor
                .tabs()
                .get(&editor.active_tab_id())
                .cloned()
                .unwrap_or_default();
            if let Some(target) = origin
                .filter(|&id| id != qf_win_id && active_tab_wids.contains(&id))
                .or_else(|| {
                    active_tab_wids.into_iter().find(|&id| {
                        id != qf_win_id && editor.window(id).is_some_and(|w| w.qf_kind.is_none())
                    })
                })
            {
                editor.focus_window(target);
            }
        }
        editor.jump_to_quickfix_entry(entry)?;
        Ok(())
    }
}
