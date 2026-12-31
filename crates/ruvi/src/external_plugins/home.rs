//! The home screen a plugin draws when Ruvi starts without a file
//! (`home` in `config.toml`, decision 0019).
//!
//! Frame 1 never waits for it: Ruvi draws the empty editor, starts the plugin
//! `home` names after that frame and sends it `home/show`. The plugin answers
//! with `ui/open` and a view of kind `home`, which this module keeps and draws
//! centered over the editor area, under every window, with no border and no
//! legend. The home never takes a key: every key goes to the editor, and the
//! home goes away for good as soon as a file is opened, the text changes or
//! Insert mode starts ([`HomeScreen::dismiss`]). The plugin then gets
//! `ui/closed`.

use ruvi_core::display_map::char_display_width;
use ruvi_core::packages::plugin_manifest::CommandDecl;
use ruvi_protocols::plugin::{
    HomeCommand, HomeShowParams, Span, Style, View, ViewId, ViewKind, methods,
};
use ruvi_tui::ui::{CellGrid, CellModifiers, CellStyle, Color, UiTheme, sanitize_text};

use super::view_style::{span_cell, style_color};
use super::views::MAX_VIEW_LINES;

/// The id of the home view. Window ids start at 1, so it never names one.
pub const HOME_VIEW: ViewId = ViewId(0);
/// Rows under the editor area: the statusline and the command line.
const STATUS_ROWS: u16 = 2;

/// A `ui/closed` to send: `plugin`'s home view went away.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HomeClosed {
    /// The plugin that drew the home.
    pub plugin: String,
}

/// The home screen and who may draw it.
#[derive(Debug, Default)]
pub struct HomeScreen {
    /// The plugin `home` names, once Ruvi asked it to show the home.
    owner: Option<String>,
    /// What the plugin asked to show.
    view: Option<View>,
    /// The home was shown and went away; it never comes back in this run.
    finished: bool,
    /// `ui/closed` notifications waiting to be sent.
    outbox: Vec<HomeClosed>,
}

impl HomeScreen {
    /// Lets `plugin` (the one `home` names) open the home view.
    pub fn expect(&mut self, plugin: &str) {
        if !self.finished {
            self.owner = Some(plugin.to_owned());
        }
    }

    /// Checks that `owner` may draw the home and that `view` can be one.
    fn check(&self, owner: &str, view: &View) -> Result<(), String> {
        if self.finished || self.owner.as_deref() != Some(owner) {
            return Err(
                "only the plugin `home` names in config.toml may open a home view, after home/show and before the home goes away"
                    .to_owned(),
            );
        }
        if view.kind != ViewKind::Home {
            return Err("the home view stays a home view".to_owned());
        }
        if !view.keys.is_empty() || view.list || view.field.is_some() || view.copy.is_some() {
            return Err("a home view takes no keys and has no cursor line".to_owned());
        }
        if view.lines.len() > MAX_VIEW_LINES {
            return Err(format!(
                "a view may have at most {MAX_VIEW_LINES} lines, this one has {}",
                view.lines.len()
            ));
        }
        Ok(())
    }

    /// `ui/open` with `kind: "home"`.
    ///
    /// # Errors
    /// A message for the plugin when it is not the home plugin, the home
    /// already went away, or the view has keys or a cursor line.
    pub fn open(&mut self, owner: &str, view: View) -> Result<ViewId, String> {
        self.check(owner, &view)?;
        self.view = Some(view);
        Ok(HOME_VIEW)
    }

    /// `ui/update` of the home view.
    ///
    /// # Errors
    /// As [`HomeScreen::open`], and when the home view is not open.
    pub fn update(&mut self, owner: &str, view: View) -> Result<(), String> {
        if self.view.is_none() {
            return Err(format!("view {} is not open", HOME_VIEW.0));
        }
        self.check(owner, &view)?;
        self.view = Some(view);
        Ok(())
    }

    /// `ui/close` of the home view: it goes away for good.
    ///
    /// # Errors
    /// When `owner` did not open the home view.
    pub fn close(&mut self, owner: &str) -> Result<(), String> {
        if self.view.is_none() || self.owner.as_deref() != Some(owner) {
            return Err(format!("view {} is not open", HOME_VIEW.0));
        }
        self.view = None;
        self.finished = true;
        Ok(())
    }

    /// Removes the home for good because the user started working (opened
    /// a file, changed the text, entered Insert mode). Returns whether it
    /// was on screen; its plugin then gets `ui/closed`.
    pub fn dismiss(&mut self) -> bool {
        self.finished = true;
        let shown = self.view.take().is_some();
        if shown && let Some(plugin) = self.owner.clone() {
            self.outbox.push(HomeClosed { plugin });
        }
        shown
    }

    /// Whether the home may still appear (its plugin was asked and it did
    /// not go away yet).
    #[must_use]
    pub const fn is_pending(&self) -> bool {
        self.owner.is_some() && !self.finished
    }

    /// Whether `plugin` was asked for the home and may still answer.
    pub(super) fn waits_for(&self, plugin: &str) -> bool {
        self.is_pending() && self.owner.as_deref() == Some(plugin)
    }

    /// The plugin asked for the home while the home has not gone away yet.
    pub(super) fn pending_owner(&self) -> Option<&str> {
        (!self.finished).then_some(self.owner.as_deref()).flatten()
    }

    /// The plugin drawing the home, while it is on screen.
    #[must_use]
    pub fn owner(&self) -> Option<&str> {
        self.view.as_ref().and(self.owner.as_deref())
    }

    /// Forgets the home of a plugin that stopped.
    pub fn drop_plugin(&mut self, plugin: &str) {
        if self.owner.as_deref() == Some(plugin) {
            self.view = None;
            self.finished = true;
        }
    }

    /// The `ui/closed` notifications to send, oldest first.
    pub fn take_outgoing(&mut self) -> Vec<HomeClosed> {
        std::mem::take(&mut self.outbox)
    }

    /// Draws the home centered in the editor area (the screen without the
    /// statusline and the command line), clearing that area first. A home
    /// larger than the area is not drawn at all, so it is never cut.
    ///
    /// The editor's cursor (line 1 of the empty buffer) is under the home,
    /// so it is hidden; a cursor below the area (the command line's) stays.
    pub fn render(&self, grid: &mut CellGrid, theme: &UiTheme) {
        let Some(view) = &self.view else {
            return;
        };
        let theme = &*self
            .owner
            .as_deref()
            .map_or(std::borrow::Cow::Borrowed(theme), |name| {
                theme.for_plugin(name)
            });
        let (cols, rows) = editor_area(grid.width(), grid.height());
        let width = view.lines.iter().map(|l| line_width(l)).max().unwrap_or(0);
        let height = view.lines.len();
        if width > usize::from(cols) || height > usize::from(rows) {
            return;
        }
        if grid.cursor_pos().is_some_and(|(row, _)| row < rows) {
            grid.set_cursor(None, grid.cursor_shape());
        }
        for row in 0..rows {
            for col in 0..cols {
                grid.set_cell_with_char(
                    row,
                    col,
                    ' ',
                    theme.fg,
                    theme.bg,
                    None,
                    CellModifiers::NONE,
                );
            }
        }
        let top = (usize::from(rows) - height) / 2;
        let left = (usize::from(cols) - width) / 2;
        let left = u16::try_from(left).unwrap_or(0);
        for (index, line) in view.lines.iter().enumerate() {
            let row = u16::try_from(top + index).unwrap_or(0);
            let mut off = 0;
            for span in line {
                let (fg, bg, modifiers) = span_cell(span, theme.bg, theme, home_color);
                let col = left.saturating_add(u16::try_from(off).unwrap_or(u16::MAX));
                off += grid.write_text(
                    row,
                    col,
                    width.saturating_sub(off),
                    &span.text,
                    CellStyle::new(fg, bg, modifiers),
                );
            }
        }
    }
}

/// Available editor area `(cols, rows)` above the statusline and command line.
#[must_use]
pub const fn editor_area(term_cols: u16, term_rows: u16) -> (u16, u16) {
    (term_cols, term_rows.saturating_sub(STATUS_ROWS))
}

/// `home/show`'s params: every command the user can type, the built-ins
/// first, then `plugin_commands` (decision 0024), so the home can point to
/// `:help` or to a plugin's command only when that plugin is installed, plus
/// the available editor area (`cols`, `rows`).
pub fn show_params<'a>(
    plugin_commands: impl Iterator<Item = &'a CommandDecl>,
    viewport: Option<(u16, u16)>,
) -> HomeShowParams {
    let builtin = crate::cmdline_completion::builtin_commands().map(|(name, desc)| HomeCommand {
        name: name.to_owned(),
        desc: desc.to_owned(),
    });
    let added = plugin_commands.map(|c| HomeCommand {
        name: c.name.to_ascii_lowercase(),
        desc: c.desc.clone(),
    });
    HomeShowParams {
        commands: builtin.chain(added).collect(),
        cols: viewport.map(|(cols, _)| cols),
        rows: viewport.map(|(_, rows)| rows),
    }
}

/// Columns a line of spans takes once control characters are escaped.
pub(super) fn line_width(line: &[Span]) -> usize {
    line.iter()
        .map(|span| {
            sanitize_text(&span.text)
                .chars()
                .map(char_display_width)
                .sum::<usize>()
        })
        .sum()
}

/// The theme color of a style on the home: like in windows, except that
/// normal text uses the editor's text color, since the home has no window.
pub(super) const fn home_color(style: Style, theme: &UiTheme) -> Color {
    match style {
        Style::Normal => theme.fg,
        other => style_color(other, theme),
    }
}

impl super::Externals {
    /// Starts the plugin `home` names and asks it to show the home screen
    /// (`home/show`). Ruvi already drew Frame 1, so the home never delays
    /// it. A plugin that is not declared and installed is skipped.
    pub(super) fn show_home(&mut self, plugin: &str) {
        if !self.declared.contains_key(plugin) {
            log::warn!(target: "ruvi::plugin", "home plugin `{plugin}` is not installed");
            return;
        }
        self.ui.home.expect(plugin);
        self.host.activate(plugin);
        let commands = self.declared.values().flat_map(|d| d.commands.iter());
        let params =
            serde_json::to_value(show_params(commands, self.home_area())).unwrap_or_default();
        self.host.notify(plugin, methods::HOME_SHOW, params);
    }

    /// The editor area of the known terminal size.
    fn home_area(&self) -> Option<(u16, u16)> {
        let (cols, rows) = self.screen?;
        Some(editor_area(cols, rows))
    }

    /// Updates the known terminal size and re-notifies the active home plugin
    /// when the available editor area changes while the home stays open.
    pub fn resize_home(&mut self, term_cols: u16, term_rows: u16) {
        let area = editor_area(term_cols, term_rows);
        let before = self.home_area();
        self.screen = Some((term_cols, term_rows));
        if before == Some(area) {
            return;
        }
        let Some(plugin) = self.ui.home.pending_owner().map(str::to_owned) else {
            return;
        };
        let commands = self.declared.values().flat_map(|d| d.commands.iter());
        let params = serde_json::to_value(show_params(commands, Some(area))).unwrap_or_default();
        self.host.notify(&plugin, methods::HOME_SHOW, params);
    }
}

#[cfg(test)]
#[path = "home_tests.rs"]
mod tests;
