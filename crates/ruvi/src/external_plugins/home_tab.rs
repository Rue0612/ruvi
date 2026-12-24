//! The home tab (decision 0041): a tab opened with `home: true`, whose one
//! window shows an empty scratch buffer of filetype [`HOME_FILETYPE`], so
//! its keys are ordinary `[keymaps]` of the `home` context. The plugin says
//! what it shows; Ruvi draws it (`home_draw`) around the tab's text box.

use compact_str::CompactString;
use ruvi_core::editor::{BufferId, EditorState, TabId};
use ruvi_modal::KeyPress;
use ruvi_modal::keymap_spec::HOME_FILETYPE;
use ruvi_protocols::jsonrpc::ResponseError;
use ruvi_protocols::plugin::{
    HomeActionParams, HomeContent, HomeItemKind, PERMISSION_DENIED, TabRef, methods,
};

use super::docked::invalid;
use super::docked_keys::single_key;
use super::host_ui::Notice;

/// Most lines a home's menu may have.
pub(crate) const MAX_MENU_ITEMS: usize = 12;
/// Most lines a home's logo may have.
pub(crate) const MAX_LOGO_LINES: usize = 40;

/// One plugin's home.
#[derive(Clone, Debug)]
pub(crate) struct HomeTab {
    pub(crate) tab: TabId,
    pub(crate) plugin: String,
    buffer: BufferId,
    pub(crate) content: HomeContent,
    /// The key of each menu line.
    keys: Vec<KeyPress>,
    /// The selected menu line.
    pub(crate) selected: usize,
}

/// What choosing a menu line asks of Ruvi.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HomeChoice {
    /// The plugin was told, or there is no such line.
    Done,
    /// Give the keys to the text box.
    Write,
    /// Open the pending list.
    Pending,
}

/// The homes plugins opened, one for each plugin.
#[derive(Clone, Debug, Default)]
pub(crate) struct HomeTabs {
    tabs: Vec<HomeTab>,
    /// The keys and names shown under the menu, from `[keymaps]`.
    pub(crate) hints: Vec<(String, &'static str)>,
    /// The user asked for the pending list, which the app opens.
    pub(crate) wants_pending: bool,
    outgoing: Vec<Notice>,
}

impl HomeTabs {
    /// The tab of `plugin`'s home, when it has one.
    pub(crate) fn of(&self, plugin: &str) -> Option<TabId> {
        self.tabs.iter().find(|t| t.plugin == plugin).map(|t| t.tab)
    }

    /// Makes tab `tab`, just opened by `plugin`, its home: the window's
    /// buffer becomes an empty scratch buffer named `title`, with no gutter.
    pub(crate) fn open(
        &mut self,
        editor: &mut EditorState,
        tab: TabId,
        plugin: &str,
        title: Option<&str>,
    ) {
        let Some(&window) = editor.tabs().get(&tab).and_then(|w| w.first()) else {
            return;
        };
        let Some(buffer) = editor.window(window).map(|w| w.buffer_id) else {
            return;
        };
        let _ = editor.set_scratch(buffer);
        let _ = editor.set_unsaved_name(buffer, title.map(CompactString::from));
        let _ = editor.set_view_buffer(buffer);
        if let Some(buf) = editor.buffer_mut(buffer) {
            buf.set_filetype(Some(CompactString::new(HOME_FILETYPE)));
        }
        let _ = editor.hide_window_gutter(window);
        self.tabs.push(HomeTab {
            tab,
            plugin: plugin.to_owned(),
            buffer,
            content: HomeContent::default(),
            keys: Vec::new(),
            selected: 0,
        });
    }

    /// `home/update`: replaces what `plugin`'s home in `tab` shows. The
    /// selection stays on its line while the line exists.
    pub(crate) fn update(
        &mut self,
        plugin: &str,
        tab: TabRef,
        content: HomeContent,
    ) -> Result<(), ResponseError> {
        let home = self.own(plugin, tab)?;
        if content.menu.len() > MAX_MENU_ITEMS {
            return Err(invalid(format!("at most {MAX_MENU_ITEMS} menu lines")));
        }
        if content.logo.len() > MAX_LOGO_LINES {
            return Err(invalid(format!("at most {MAX_LOGO_LINES} logo lines")));
        }
        let keys = content.menu.iter().map(|item| single_key(&item.key));
        home.keys = keys.collect::<Result<_, _>>()?;
        home.selected = home.selected.min(content.menu.len().saturating_sub(1));
        home.content = content;
        Ok(())
    }

    /// The home of `plugin` in `tab`, or why it may not touch it.
    pub(crate) fn own(&mut self, plugin: &str, tab: TabRef) -> Result<&mut HomeTab, ResponseError> {
        self.tabs
            .iter_mut()
            .find(|t| t.tab.0 == tab.0 && t.plugin == plugin)
            .ok_or_else(|| {
                let message = format!("tab {} is not this plugin's home", tab.0);
                ResponseError::new(PERMISSION_DENIED, message)
            })
    }

    /// The home in the active tab, while its window shows it.
    pub(crate) fn here(&self, editor: &EditorState) -> Option<&HomeTab> {
        self.tabs
            .iter()
            .find(|t| t.tab == editor.active_tab_id() && t.buffer == editor.active_buffer_id())
    }

    fn here_mut(&mut self, editor: &EditorState) -> Option<&mut HomeTab> {
        self.tabs
            .iter_mut()
            .find(|t| t.tab == editor.active_tab_id() && t.buffer == editor.active_buffer_id())
    }

    /// Selects a menu line: `pick` gets the selected one and the last one.
    pub(crate) fn select(&mut self, editor: &EditorState, pick: fn(usize, usize) -> usize) {
        if let Some(home) = self.here_mut(editor) {
            let last = home.content.menu.len().saturating_sub(1);
            home.selected = pick(home.selected, last).min(last);
        }
    }

    /// The menu line `key` chooses.
    pub(crate) fn line_of(&self, editor: &EditorState, key: KeyPress) -> Option<usize> {
        let key = key.normalized();
        self.here(editor)?.keys.iter().position(|k| *k == key)
    }

    /// Chooses menu line `line` of the home in the active tab.
    pub(crate) fn choose(&mut self, editor: &EditorState, line: usize) -> HomeChoice {
        let Some(home) = self.here_mut(editor) else {
            return HomeChoice::Done;
        };
        let Some(item) = home.content.menu.get(line) else {
            return HomeChoice::Done;
        };
        home.selected = line;
        match item.kind {
            HomeItemKind::Write => HomeChoice::Write,
            HomeItemKind::Pending => HomeChoice::Pending,
            HomeItemKind::Action => {
                let params = HomeActionParams {
                    tab: TabRef(home.tab.0),
                    action: item.action.clone(),
                };
                let notice = Notice {
                    plugin: home.plugin.clone(),
                    method: methods::HOME_ACTION,
                    params: serde_json::to_value(params).unwrap_or_default(),
                };
                self.outgoing.push(notice);
                HomeChoice::Done
            }
        }
    }

    /// Closes the home in `tab`. When it is the only tab, an empty one takes
    /// its place.
    pub(crate) fn close(&mut self, editor: &mut EditorState, tab: TabId) {
        if editor.tab_order() == [tab] {
            let _ = editor.new_tab();
        }
        let _ = editor.close_tab_by_id(tab);
        self.forget_closed(editor);
    }

    /// Forgets the homes of closed tabs, and closes those of plugins not in
    /// `running`: nothing could answer them.
    pub(crate) fn retain(&mut self, editor: &mut EditorState, running: &[String]) {
        let orphans: Vec<TabId> = self
            .tabs
            .iter()
            .filter(|t| !running.contains(&t.plugin))
            .map(|t| t.tab)
            .collect();
        for tab in orphans {
            self.close(editor, tab);
        }
        self.forget_closed(editor);
    }

    fn forget_closed(&mut self, editor: &mut EditorState) {
        self.tabs.retain(|t| {
            let open = editor.tabs().contains_key(&t.tab);
            if !open {
                let _ = editor.delete_buffer(t.buffer, true);
            }
            open
        });
    }

    /// The notifications queued since the last call.
    pub(super) fn take_outgoing(&mut self) -> Vec<Notice> {
        std::mem::take(&mut self.outgoing)
    }
}

#[cfg(test)]
#[path = "home_tab_tests.rs"]
mod tests;
