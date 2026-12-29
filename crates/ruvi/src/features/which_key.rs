//! Key hints panel, after Rue's which-key.nvim setup (`delay = 0`).
//!
//! When a multi-key command is in progress (`<leader>`, `g`, `z`, `[`, `]`,
//! `<C-w>`, `"`, `'`, an operator, charwise Visual), a panel lists the keys
//! that can come next and what each does, groups as `+Name` last. It is a low
//! band across the bottom or a box in the corner (`which_key_position`), with
//! `which_key_rows` rows of keys. It never covers the cursor's row, and says
//! how much of the list it shows.
//!
//! The modal engine works out the hints ([`ruvi_modal::ModalEngine::key_hints`]);
//! this plugin fills in register and mark contents from the editor. Placing
//! is in `layout`, drawing in `draw`.

mod draw;
mod entries;
mod layout;
#[cfg(test)]
mod tests;

use ruvi_core::display_map::char_display_width;
use ruvi_core::editor::{EditorState, KeyHintsPanel};
use ruvi_modal::{KeyCode, KeyContinuation, KeyHintKind, KeyHints, KeyModifiers, KeyPress};
use ruvi_tui::ui::{CellGrid, MouseEvent, MouseKind, UiTheme};

use self::entries::{Entry, key_label, mark_entries, register_entries, title, typed_keys};
use self::layout::Panel;
pub use self::layout::Screen;
use crate::plugin::{EventKind, LoadOn, Plugin, PluginContext, PluginEvent, PluginSpec};

/// Name of the key hints plugin.
pub const PLUGIN_NAME: &str = "which_key";

/// The plugin's spec: loaded on the first key hint, like which-key's `VeryLazy`.
#[must_use]
pub fn plugin_spec(have_nerd_font: bool) -> PluginSpec {
    PluginSpec {
        name: PLUGIN_NAME,
        load_on: LoadOn::Lazy,
        events: &[EventKind::KeyHints],
        command_prefix: None,
        factory: Box::new(move || Box::new(WhichKey::new(have_nerd_font))),
    }
}

/// The key hints panel.
#[derive(Debug, Default)]
pub struct WhichKey {
    have_nerd_font: bool,
    /// The keys typed so far.
    keys: String,
    title: &'static str,
    entries: Vec<Entry>,
    settings: KeyHintsPanel,
    /// Screenful shown when the entries overflow.
    page: usize,
}

impl WhichKey {
    /// Creates a hidden panel.
    #[must_use]
    pub fn new(have_nerd_font: bool) -> Self {
        Self {
            have_nerd_font,
            ..Self::default()
        }
    }

    /// `true` while the panel is shown.
    #[must_use]
    pub fn is_visible(&self) -> bool {
        !self.entries.is_empty()
    }

    /// Shows `hints` (or hides the panel for `None`), reading register and
    /// mark contents and the panel's settings from `editor`.
    pub fn show(&mut self, hints: Option<&KeyHints>, editor: &EditorState) {
        self.page = 0;
        self.settings = editor.key_hints_panel();
        let Some(hints) = hints else {
            self.entries.clear();
            return;
        };
        self.keys = typed_keys(&hints.prefix, hints.leader);
        self.title = title(hints.kind, &hints.prefix);
        self.entries = match hints.kind {
            KeyHintKind::Registers => register_entries(editor),
            KeyHintKind::Marks => mark_entries(editor),
            KeyHintKind::Keys | KeyHintKind::Motions | KeyHintKind::TextObjects => {
                hints.hints.iter().map(|h| self.entry(h)).collect()
            }
        };
    }

    /// Scrolls an overflowing panel with `<C-d>` / `<C-u>`. Returns `true`
    /// when `key` was used.
    pub fn scroll_key(&mut self, key: KeyPress, screen: Screen) -> bool {
        if key.modifiers != KeyModifiers::CTRL {
            return false;
        }
        match key.code {
            KeyCode::Char('d') => self.scroll(screen, true),
            KeyCode::Char('u') => self.scroll(screen, false),
            _ => false,
        }
    }

    /// Scrolls with the wheel over the panel. Returns `true` when the event
    /// was the panel's, so the file under it stays still.
    pub fn wheel(&mut self, mouse: MouseEvent, screen: Screen) -> bool {
        let down = match mouse.kind {
            MouseKind::ScrollDown => true,
            MouseKind::ScrollUp => false,
            _ => return false,
        };
        let over = self
            .place(screen)
            .is_some_and(|panel| panel.contains(mouse.column, mouse.row));
        if over {
            self.scroll(screen, down);
        }
        over
    }

    /// Moves one screenful. `false` when everything already fits.
    fn scroll(&mut self, screen: Screen, down: bool) -> bool {
        let Some(panel) = self.place(screen) else {
            return false;
        };
        let last = panel.pages(self.entries.len()) - 1;
        if last == 0 {
            return false;
        }
        let page = self.page.min(last);
        self.page = if down {
            (page + 1).min(last)
        } else {
            page.saturating_sub(1)
        };
        true
    }

    fn place(&self, screen: Screen) -> Option<Panel> {
        layout::place(&self.entries, screen, self.settings)
    }

    fn entry(&self, hint: &KeyContinuation) -> Entry {
        Entry {
            key: key_label(hint.key, self.have_nerd_font),
            desc: if hint.group {
                format!("+{}", hint.description)
            } else {
                hint.description.to_string()
            },
            group: hint.group,
            value: false,
        }
    }
}

impl Plugin for WhichKey {
    fn name(&self) -> &'static str {
        PLUGIN_NAME
    }

    fn on_event(&mut self, event: &PluginEvent, cx: &mut PluginContext<'_>) {
        if let PluginEvent::KeyHints(hints) = event {
            self.show(hints.as_ref(), cx.editor);
        }
    }

    fn render(&self, grid: &mut CellGrid, theme: &UiTheme) {
        let screen = Screen {
            cols: grid.width(),
            rows: grid.height(),
            cursor: grid.cursor_pos(),
        };
        let Some(panel) = self.place(screen) else {
            return;
        };
        let page = self.page.min(panel.pages(self.entries.len()) - 1);
        let header = draw::Header {
            keys: &self.keys,
            title: self.title,
        };
        let first = page * panel.per_page();
        draw::panel(grid, theme, &panel, &header, &self.entries, first);
    }
}

fn text_width(text: &str) -> usize {
    text.chars().map(|c| char_display_width(c).max(1)).sum()
}
