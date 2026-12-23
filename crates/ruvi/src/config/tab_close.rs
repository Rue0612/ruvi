//! `tab_close_button`, `tab_close_icon` and `tab_close_padding`: the close
//! button after each tab's label on the tabline.

use ruvi_core::editor::{TAB_CLOSE_ICON_NERD, TAB_CLOSE_ICON_PLAIN, TabClose, TabCloseButton};
use serde::{Deserialize, Serialize};

use super::RuviConfig;

/// Which tabs show their close button (`tab_close_button`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TabCloseButtonName {
    /// Only the tab under the mouse.
    #[default]
    Hover,
    /// The current tab and the tab under the mouse.
    Current,
    /// Every tab.
    All,
    /// No tab, and no room is kept for it.
    Never,
}

impl From<TabCloseButtonName> for TabCloseButton {
    fn from(name: TabCloseButtonName) -> Self {
        match name {
            TabCloseButtonName::Hover => Self::Hover,
            TabCloseButtonName::Current => Self::Current,
            TabCloseButtonName::All => Self::All,
            TabCloseButtonName::Never => Self::Never,
        }
    }
}

impl RuviConfig {
    /// The tabline close button settings, with the icon picked from
    /// `have_nerd_font` when `tab_close_icon` is empty.
    #[must_use]
    pub fn tab_close(&self) -> TabClose {
        let icon = if !self.tab_close_icon.is_empty() {
            self.tab_close_icon.clone()
        } else if self.have_nerd_font {
            TAB_CLOSE_ICON_NERD.to_owned()
        } else {
            TAB_CLOSE_ICON_PLAIN.to_owned()
        };
        TabClose {
            button: self.tab_close_button.into(),
            icon,
            padding: self.tab_close_padding,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_icon_follows_have_nerd_font() {
        let mut config = RuviConfig::default();
        assert_eq!(config.tab_close().icon, TAB_CLOSE_ICON_NERD);
        config.have_nerd_font = false;
        assert_eq!(config.tab_close().icon, TAB_CLOSE_ICON_PLAIN);
        config.tab_close_icon = "x".to_owned();
        assert_eq!(config.tab_close().icon, "x");
    }

    #[test]
    fn button_names_parse_from_toml() {
        #[derive(Deserialize)]
        struct Wrap {
            b: TabCloseButtonName,
        }
        for (text, name) in [
            ("hover", TabCloseButtonName::Hover),
            ("current", TabCloseButtonName::Current),
            ("all", TabCloseButtonName::All),
            ("never", TabCloseButtonName::Never),
        ] {
            let wrap: Wrap = toml::from_str(&format!("b = \"{text}\"")).unwrap();
            assert_eq!(wrap.b, name);
        }
    }
}
