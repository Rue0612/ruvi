//! Colors of plugin UI (decision 0033): a theme sets the style roles all
//! together or none, and a role left unset is derived from the theme's
//! general colors, so a theme that doesn't know plugins still gives them
//! readable colors. A theme can also color one plugin alone
//! (`[plugin.<name>]`).

use std::borrow::Cow;

use ruvi_core::highlight::HighlightGroup;

use super::{Color, SyntaxStyle, UiTheme};

/// What a plugin's text or mark means; each role has one color.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PluginRole {
    /// Highlighted text (derived from `Keyword`).
    Accent,
    /// Key names in legends (derived from `Number`).
    Key,
    /// Secondary text (derived from `sign_fg`).
    Muted,
    /// Something went well (derived from `String`).
    Ok,
    /// Needs attention (derived from `diagnostic_warn_fg`).
    Warn,
    /// Failed (derived from `diagnostic_error_fg`).
    Error,
    /// Neutral information (derived from `Function`).
    Info,
    /// The brand color: the built-in theme sets ruvi's, which every theme
    /// inherits, since it draws the logo.
    Brand,
    /// The darker brand color, set like [`PluginRole::Brand`].
    BrandDark,
}

/// The role colors a theme sets; `None` means derived.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PluginColors {
    /// `plugin_accent_fg` / `accent_fg`.
    pub accent_fg: Option<Color>,
    /// `plugin_key_fg` / `key_fg`.
    pub key_fg: Option<Color>,
    /// `plugin_muted_fg` / `muted_fg`.
    pub muted_fg: Option<Color>,
    /// `plugin_ok_fg` / `ok_fg`.
    pub ok_fg: Option<Color>,
    /// `plugin_warn_fg` / `warn_fg`.
    pub warn_fg: Option<Color>,
    /// `plugin_error_fg` / `error_fg`.
    pub error_fg: Option<Color>,
    /// `plugin_info_fg` / `info_fg`.
    pub info_fg: Option<Color>,
    /// `plugin_brand_fg` / `brand_fg`.
    pub brand_fg: Option<Color>,
    /// `plugin_brand_dark_fg` / `brand_dark_fg`.
    pub brand_dark_fg: Option<Color>,
}

impl PluginColors {
    /// No role set: every color is derived.
    pub const UNSET: Self = Self {
        accent_fg: None,
        key_fg: None,
        muted_fg: None,
        ok_fg: None,
        warn_fg: None,
        error_fg: None,
        info_fg: None,
        brand_fg: None,
        brand_dark_fg: None,
    };

    /// The color set for `role`, if any.
    #[must_use]
    pub const fn get(&self, role: PluginRole) -> Option<Color> {
        match role {
            PluginRole::Accent => self.accent_fg,
            PluginRole::Key => self.key_fg,
            PluginRole::Muted => self.muted_fg,
            PluginRole::Ok => self.ok_fg,
            PluginRole::Warn => self.warn_fg,
            PluginRole::Error => self.error_fg,
            PluginRole::Info => self.info_fg,
            PluginRole::Brand => self.brand_fg,
            PluginRole::BrandDark => self.brand_dark_fg,
        }
    }

    /// `self` with every role that `over` sets taken from `over`.
    #[must_use]
    pub const fn overlaid(self, over: &Self) -> Self {
        const fn pick(over: Option<Color>, base: Option<Color>) -> Option<Color> {
            match over {
                Some(c) => Some(c),
                None => base,
            }
        }
        Self {
            accent_fg: pick(over.accent_fg, self.accent_fg),
            key_fg: pick(over.key_fg, self.key_fg),
            muted_fg: pick(over.muted_fg, self.muted_fg),
            ok_fg: pick(over.ok_fg, self.ok_fg),
            warn_fg: pick(over.warn_fg, self.warn_fg),
            error_fg: pick(over.error_fg, self.error_fg),
            info_fg: pick(over.info_fg, self.info_fg),
            brand_fg: pick(over.brand_fg, self.brand_fg),
            brand_dark_fg: pick(over.brand_dark_fg, self.brand_dark_fg),
        }
    }
}

impl UiTheme {
    /// The color of `role`: the theme's own when set, else derived from
    /// the theme's general colors.
    #[must_use]
    pub const fn plugin_fg(&self, role: PluginRole) -> Color {
        match self.plugin.get(role) {
            Some(color) => color,
            None => self.derived_plugin_fg(role),
        }
    }

    /// The color `role` gets when no theme sets it.
    #[must_use]
    pub const fn derived_plugin_fg(&self, role: PluginRole) -> Color {
        match role {
            PluginRole::Accent => self.syntax_fg(HighlightGroup::Keyword),
            PluginRole::Key => self.syntax_fg(HighlightGroup::Number),
            PluginRole::Muted => self.sign_fg,
            PluginRole::Ok => self.syntax_fg(HighlightGroup::String),
            PluginRole::Warn => self.diagnostic_warn_fg,
            PluginRole::Error => self.diagnostic_error_fg,
            PluginRole::Info => self.syntax_fg(HighlightGroup::Function),
            PluginRole::Brand | PluginRole::BrandDark => self.fg,
        }
    }

    /// The text color of syntax `group`, or the normal text color.
    const fn syntax_fg(&self, group: HighlightGroup) -> Color {
        match self.syntax.get(group) {
            Some(SyntaxStyle {
                fg: Some(color), ..
            }) => color,
            _ => self.fg,
        }
    }

    /// The theme as plugin `name` sees it: its `[plugin.<name>]` colors win
    /// over the shared roles. Borrowed when the theme has no such table.
    #[must_use]
    pub fn for_plugin(&self, name: &str) -> Cow<'_, Self> {
        match self.plugin_themes.get(name) {
            Some(own) => {
                let mut theme = self.clone();
                theme.plugin = theme.plugin.overlaid(own);
                Cow::Owned(theme)
            }
            None => Cow::Borrowed(self),
        }
    }
}
