//! What the home tab's keys and clicks do (decision 0041): commands bound in
//! the `home` context of `[keymaps]`, the menu's own keys, and the mouse.

use ruvi_core::editor::EditorState;
use ruvi_modal::keymap_spec::{DefaultBinding, HOME_CONTEXT, HOME_FILETYPE};
use ruvi_modal::{Action, KeyPress, KeyScope, KeymapRegistry, Mode};
use ruvi_protocols::jsonrpc::ResponseError;
use ruvi_protocols::plugin::{
    HomeCloseParams, PERMISSION_DENIED, TabOpenParams, TabOpenResult, TabRef, UiInputOpenParams,
    UiInputOpenResult,
};
use ruvi_tui::ui::{CellGrid, UiTheme};

use super::chat_tab::chat_area;
use super::home_draw::{HomeHit, HomeLayout, Shown, render};
use super::home_tab::HomeChoice;
use super::host_ui::PluginUi;
use super::tabs;
use crate::app::plugin_ui::is_blank;

/// Selects the next menu line.
const NEXT_ITEM: &str = "home.next_item";
/// Selects the previous menu line.
const PREV_ITEM: &str = "home.prev_item";
/// Selects the first menu line.
const FIRST_ITEM: &str = "home.first_item";
/// Selects the last menu line.
const LAST_ITEM: &str = "home.last_item";
/// Opens the selected menu line.
const OPEN_ITEM: &str = "home.open_item";
/// Goes to the text box (Insert mode).
const INSERT: &str = "home.insert";
/// Closes the home.
const CLOSE: &str = "home.close";

const fn key(keys: &'static str, action: &'static str, desc: &'static str) -> DefaultBinding {
    DefaultBinding {
        context: HOME_CONTEXT,
        keys,
        action,
        desc,
    }
}

/// Default keys of the home tab. The menu's letters are the plugin's.
pub(crate) const KEYS: &[DefaultBinding] = &[
    key("j", NEXT_ITEM, "Next line"),
    key("<Down>", NEXT_ITEM, "Next line"),
    key("k", PREV_ITEM, "Previous line"),
    key("<Up>", PREV_ITEM, "Previous line"),
    key("gg", FIRST_ITEM, "First line"),
    key("G", LAST_ITEM, "Last line"),
    key("<CR>", OPEN_ITEM, "Open the line"),
    key("i", INSERT, "Write a message"),
    key("a", INSERT, "Write a message"),
    key("I", INSERT, "Write a message"),
    key("A", INSERT, "Write a message"),
    key("q", CLOSE, "Close the home"),
];

/// The commands named under the menu, with the word for each group.
const HINTS: &[(&[&str], &str)] = &[
    (&[NEXT_ITEM, PREV_ITEM], "move"),
    (&[OPEN_ITEM], "open"),
    (&[INSERT], "write"),
    (&[CLOSE], "close"),
];

/// Whether `id` is one of the home commands.
#[must_use]
pub(crate) fn is_home_command(id: &str) -> bool {
    KEYS.iter().any(|k| k.action == id)
}

/// Told when a home key runs outside a home tab.
const NO_HOME: &str = "No home in this tab";
/// Why a home that answers `home/show` is refused.
const TOO_LATE: &str = "only the plugin `home` names in config.toml may open a home at the start, after home/show and before the user starts working";

/// The keys of each group of [`HINTS`], as the user set them. The default
/// key of a command is named first.
fn hints(registry: &KeymapRegistry) -> Vec<(String, &'static str)> {
    let entries = registry.entries_for_scope(&KeyScope::ModeFiletype {
        mode: Mode::Normal,
        filetype: HOME_FILETYPE.into(),
    });
    let key_of = |id: &&str| {
        let mut bound: Vec<String> = entries
            .iter()
            .filter(|e| matches!(&e.action, Action::Custom(c) if c.as_str() == *id))
            .map(|e| e.sequence.to_notation())
            .collect();
        let defaults = KEYS.iter().filter(|k| k.action == *id);
        let mut kept = defaults.filter(|k| bound.iter().any(|b| b == k.keys));
        let first = kept.next().map(|k| k.keys.to_owned());
        first.or_else(|| bound.pop())
    };
    let group = |(ids, name): &(&[&str], &'static str)| {
        let keys: Vec<String> = ids.iter().filter_map(key_of).collect();
        (!keys.is_empty()).then(|| (keys.join(" "), *name))
    };
    HINTS.iter().filter_map(group).collect()
}

/// Whether the active tab is still the empty one Ruvi starts with.
fn is_untouched(editor: &EditorState) -> bool {
    let windows = editor.tabs().get(&editor.active_tab_id());
    is_blank(editor) && windows.is_some_and(|w| w.len() == 1)
}

impl PluginUi {
    /// Serves `tab/open`: a plain tab, a chat, a transcript or a home.
    pub(super) fn open_tab(
        &mut self,
        editor: &mut EditorState,
        scope: tabs::TabOpenScope<'_>,
        params: &TabOpenParams,
    ) -> Result<TabOpenResult, ResponseError> {
        let plugin = scope.plugin;
        let title = params.title.as_deref();
        let start = (editor.active_tab_id(), editor.active_buffer_id());
        let asked = params.home && self.home.waits_for(plugin) && is_untouched(editor);
        if params.at_start && !asked {
            return Err(ResponseError::new(PERMISSION_DENIED, TOO_LATE));
        }
        if params.home
            && let Some(tab) = self.homes.of(plugin)
        {
            let _ = editor.switch_tab(tab);
            self.docked.set_focus(tab, true);
            return Ok(TabOpenResult {
                tab: TabRef(tab.0),
                buffer: None,
            });
        }
        let mut result = tabs::open(editor, &mut self.tabs, scope, params)?;
        let tab = ruvi_core::editor::TabId(result.tab.0);
        if params.home {
            self.homes.open(editor, tab, plugin, title);
        } else if params.chat {
            self.chats.open(editor, tab, plugin, title);
        } else if params.transcript {
            result.buffer = self.docked.add_transcript(editor, tab, plugin);
        }
        if params.at_start {
            let _ = self.home.dismiss();
            let _ = editor.close_tab_by_id(start.0);
            let _ = editor.delete_buffer(start.1, false);
        }
        Ok(result)
    }

    /// Serves `ui/input/open`. The box of a home is drawn inside it.
    pub(super) fn open_input(
        &mut self,
        editor: &mut EditorState,
        plugin: &str,
        params: UiInputOpenParams,
    ) -> Result<UiInputOpenResult, ResponseError> {
        let tab = ruvi_core::editor::TabId(params.tab.0);
        let result = self.docked.open(plugin, params, &self.tabs)?;
        if self.homes.of(plugin) == Some(tab) {
            self.docked.float(tab);
        }
        let _ = self.docked.sync_rows(editor);
        Ok(result)
    }

    /// Serves `home/close`.
    pub(super) fn close_home(
        &mut self,
        editor: &mut EditorState,
        plugin: &str,
        params: HomeCloseParams,
    ) -> Result<(), ResponseError> {
        let tab = self.homes.own(plugin, params.tab)?.tab;
        self.homes.close(editor, tab);
        Ok(())
    }

    /// Runs home command `id` in the home of the active tab. Returns the
    /// message to show, if any.
    pub(crate) fn home_command(&mut self, id: &str, editor: &mut EditorState) -> Option<String> {
        let Some(home) = self.homes.here(editor) else {
            return Some(NO_HOME.to_owned());
        };
        let (tab, selected) = (home.tab, home.selected);
        match id {
            NEXT_ITEM => self.homes.select(editor, |at, _| at.saturating_add(1)),
            PREV_ITEM => self.homes.select(editor, |at, _| at.saturating_sub(1)),
            FIRST_ITEM => self.homes.select(editor, |_, _| 0),
            LAST_ITEM => self.homes.select(editor, |_, last| last),
            OPEN_ITEM => self.choose_home_line(editor, selected),
            INSERT => self.docked.set_focus(tab, true),
            CLOSE => self.homes.close(editor, tab),
            _ => {}
        }
        None
    }

    fn choose_home_line(&mut self, editor: &EditorState, line: usize) {
        match self.homes.choose(editor, line) {
            HomeChoice::Done => {}
            HomeChoice::Write => self.docked.set_focus(editor.active_tab_id(), true),
            HomeChoice::Pending => self.homes.wants_pending = true,
        }
    }

    /// Feeds `key` to the menu of the home in the active tab, in Normal mode
    /// with no keys pending. Returns whether a line has it.
    pub(crate) fn home_key(&mut self, key: KeyPress, editor: &EditorState) -> bool {
        if self.docked.has_focus(editor.active_tab_id()) {
            return false;
        }
        let Some(line) = self.homes.line_of(editor, key) else {
            return false;
        };
        self.choose_home_line(editor, line);
        true
    }

    /// Where the home of the active tab puts its parts.
    fn home_layout(&self, editor: &EditorState) -> Option<HomeLayout> {
        let home = self.homes.here(editor)?;
        let input = self.docked.inputs.get(&home.tab);
        Some(HomeLayout::new(chat_area(editor), home, input))
    }

    /// Draws the home of the active tab over its window.
    pub(crate) fn render_home(&self, editor: &EditorState, grid: &mut CellGrid, theme: &UiTheme) {
        let (Some(home), Some(layout)) = (self.homes.here(editor), self.home_layout(editor)) else {
            return;
        };
        let shown = Shown {
            home,
            input: self.docked.inputs.get(&home.tab),
            hints: &self.homes.hints,
            pending: self.chats.pending_count(),
        };
        render(&layout, &shown, grid, &theme.for_plugin(&home.plugin));
    }

    /// A left click in a home tab: in the text box it goes there, and a
    /// menu line opens. Returns whether the click was in a home.
    pub(crate) fn home_click(&mut self, editor: &EditorState, at: (u16, u16)) -> bool {
        let Some(layout) = self.home_layout(editor) else {
            return false;
        };
        match layout.hit(at) {
            Some(HomeHit::Box) => self.docked.set_focus(editor.active_tab_id(), true),
            Some(HomeHit::Line(line)) => self.choose_home_line(editor, line),
            None => {}
        }
        crate::rect_contains(chat_area(editor), at.0, at.1)
    }

    /// Reads the keys shown under the menu from the user's `[keymaps]`.
    pub(crate) fn sync_home_hints(&mut self, editor: &EditorState, registry: &KeymapRegistry) {
        if self.homes.here(editor).is_some() {
            self.homes.hints = hints(registry);
        }
    }
}
