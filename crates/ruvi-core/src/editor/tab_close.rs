//! The close button drawn after each tab's label on the tabline, and the tab
//! under the mouse that shows it.

use std::time::{Duration, Instant};

use unicode_width::UnicodeWidthStr;

use super::{EditorState, TabId};

/// Close icon used without a Nerd Font.
pub const TAB_CLOSE_ICON_PLAIN: &str = "✕";
/// Close icon used with a Nerd Font (`nf-md-close`).
pub const TAB_CLOSE_ICON_NERD: &str = "\u{F0156}";
/// Default blank columns between a tab's label and its close icon.
pub const TAB_CLOSE_DEFAULT_PADDING: u16 = 2;

/// Longest time between the two clicks of a double click on a tab.
const TAB_DOUBLE_CLICK: Duration = Duration::from_millis(500);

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

    /// Records a left click on tab `id` at `now`, and tells whether it is the
    /// second of a double click.
    pub fn click_tab(&mut self, id: TabId, now: Instant) -> bool {
        let double = self.clicked_tab.is_some_and(|(tab, at)| {
            tab == id && now.saturating_duration_since(at) <= TAB_DOUBLE_CLICK
        });
        self.clicked_tab = (!double).then_some((id, now));
        double
    }
}

#[cfg(test)]
mod tests {
    use super::super::LayoutError;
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
    fn a_double_click_is_two_quick_clicks_on_one_tab() {
        let mut editor = EditorState::new();
        let (first, second) = (editor.active_tab_id(), editor.new_tab());
        let start = Instant::now();
        assert!(!editor.click_tab(first, start));
        assert!(!editor.click_tab(second, start));
        assert!(editor.click_tab(second, start + TAB_DOUBLE_CLICK));
        assert!(
            !editor.click_tab(second, start + TAB_DOUBLE_CLICK),
            "a third click"
        );
        assert!(
            !editor.click_tab(second, start + TAB_DOUBLE_CLICK * 3),
            "too late"
        );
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
