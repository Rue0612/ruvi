//! The close button drawn after each tab's label on the tabline, and the tab
//! under the mouse that shows it.

use unicode_width::UnicodeWidthStr;

use super::{EditorState, LayoutError, TabId};

/// Close icon used without a Nerd Font.
pub const TAB_CLOSE_ICON_PLAIN: &str = "✕";
/// Close icon used with a Nerd Font (`nf-md-close`).
pub const TAB_CLOSE_ICON_NERD: &str = "\u{F0156}";
/// Default blank columns between a tab's label and its close icon.
pub const TAB_CLOSE_DEFAULT_PADDING: u16 = 2;

/// Which tabs show their close button (`tab_close_button` in `config.toml`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TabCloseButton {
    /// Only the tab under the mouse.
    #[default]
    Hover,
    /// The current tab and the tab under the mouse.
    Current,
    /// Every tab.
    All,
    /// No tab: no room is kept for the button either.
    Never,
}

/// Close button settings for the tabline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TabClose {
    /// Which tabs show the button.
    pub button: TabCloseButton,
    /// Icon drawn for the button.
    pub icon: String,
    /// Blank columns between the label and the icon.
    pub padding: u16,
}

impl Default for TabClose {
    fn default() -> Self {
        Self {
            button: TabCloseButton::default(),
            icon: TAB_CLOSE_ICON_PLAIN.to_owned(),
            padding: TAB_CLOSE_DEFAULT_PADDING,
        }
    }
}

impl TabClose {
    /// No close buttons and no room for them: the editor's state until the
    /// host sets the user's settings.
    #[must_use]
    pub fn hidden() -> Self {
        Self {
            button: TabCloseButton::Never,
            ..Self::default()
        }
    }

    /// Columns every tab keeps for the padding and the icon, shown or not,
    /// so tabs never move when the mouse passes over them.
    #[must_use]
    pub fn reserved_width(&self) -> usize {
        if self.button == TabCloseButton::Never {
            0
        } else {
            usize::from(self.padding) + self.icon.width()
        }
    }

    /// Whether a tab shows its button.
    #[must_use]
    pub fn shows(&self, active: bool, hovered: bool) -> bool {
        match self.button {
            TabCloseButton::Hover => hovered,
            TabCloseButton::Current => active || hovered,
            TabCloseButton::All => true,
            TabCloseButton::Never => false,
        }
    }
}

impl EditorState {
    /// Sets the tabline's close button settings.
    pub fn set_tab_close(&mut self, tab_close: TabClose) {
        self.tab_close = tab_close;
    }

    /// The tabline's close button settings.
    #[must_use]
    pub const fn tab_close(&self) -> &TabClose {
        &self.tab_close
    }

    /// Records the tab under the mouse. Returns `true` when it changed, so
    /// the caller redraws.
    pub fn set_hovered_tab(&mut self, tab: Option<TabId>) -> bool {
        let changed = self.hovered_tab != tab;
        self.hovered_tab = tab;
        changed
    }

    /// Closes tabpage `id`, keeping the current tab current when `id` is
    /// another tab. Buffers stay loaded, as with [`EditorState::close_tab`].
    ///
    /// # Errors
    ///
    /// `LayoutError::CannotCloseLastWindow` when `id` is the only tabpage.
    pub fn close_tab_by_id(&mut self, id: TabId) -> Result<TabId, LayoutError> {
        let current = self.active_tab;
        if id != current && !self.switch_tab(id) {
            return Ok(current);
        }
        let next = self.close_tab()?;
        if id != current && self.switch_tab(current) {
            return Ok(current);
        }
        Ok(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hovered_tab_reports_changes_only() {
        let mut editor = EditorState::new();
        let tab = editor.active_tab_id();
        assert!(editor.set_hovered_tab(Some(tab)));
        assert!(!editor.set_hovered_tab(Some(tab)));
        assert!(editor.tab_snapshots()[0].hovered);
        assert!(editor.set_hovered_tab(None));
    }

    #[test]
    fn closing_another_tab_keeps_the_current_one() {
        let mut editor = EditorState::new();
        let first = editor.active_tab_id();
        let second = editor.new_tab();
        let third = editor.new_tab();
        let _ = editor.switch_tab(second);
        assert_eq!(editor.close_tab_by_id(first), Ok(second));
        assert_eq!(editor.active_tab_id(), second);
        assert_eq!(editor.tab_count(), 2);
        assert_eq!(editor.close_tab_by_id(second), Ok(third));
        assert_eq!(
            editor.close_tab_by_id(third),
            Err(LayoutError::CannotCloseLastWindow)
        );
    }

    #[test]
    fn room_and_visibility_follow_the_button() {
        let tc = |button| TabClose {
            button,
            icon: "✕".to_owned(),
            padding: 2,
        };
        assert_eq!(tc(TabCloseButton::Hover).reserved_width(), 3);
        assert_eq!(tc(TabCloseButton::Never).reserved_width(), 0);
        assert!(tc(TabCloseButton::Hover).shows(false, true));
        assert!(!tc(TabCloseButton::Hover).shows(true, false));
        assert!(tc(TabCloseButton::Current).shows(true, false));
        assert!(tc(TabCloseButton::All).shows(false, false));
        assert_eq!(TabClose::hidden().reserved_width(), 0);
    }
}
