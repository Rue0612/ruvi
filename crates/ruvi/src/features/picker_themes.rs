//! Theme picker source (`<leader>st` / `picker.themes`): lists built-in and
//! custom themes, previews each theme live as the selection moves, applies on
//! `<CR>`, saves to `config.toml` on `<C-s>`, and restores the prior theme on
//! `<Esc>` / `<C-c>`.

use std::ops::Range;

use ruvi_tui::ui::KeyHint;

use super::Picker;
use super::source::{DisplayState, PickerSource, Role, Row, Span, count_of};
use crate::file_index::Ranker;
use crate::plugin::{HostRequest, PluginContext};
use crate::theme::ThemeEntry;

/// Command that opens the theme picker.
pub(crate) const THEMES_COMMAND: &str = "picker.themes";

const THEME_KEYS: &[KeyHint] = &[
    ("Enter", "apply"),
    ("Ctrl-s", "save"),
    ("Ctrl-n/p", "move"),
    ("Esc", "cancel"),
];

const MAX_NAME_COLS: usize = 32;
const NAME_GAP: usize = 2;

pub(super) struct ThemesSource {
    entries: Vec<ThemeEntry>,
    active: String,
    name_cols: usize,
    ranker: Ranker,
    hits: Vec<usize>,
}

impl ThemesSource {
    fn new(entries: Vec<ThemeEntry>, active: String) -> Self {
        let longest = entries.iter().map(|e| e.name.chars().count()).max();
        Self {
            name_cols: longest.unwrap_or(0).min(MAX_NAME_COLS),
            entries,
            active,
            ranker: Ranker::new(),
            hits: Vec::new(),
        }
    }

    fn selected_entry(&self, index: usize) -> Option<&ThemeEntry> {
        let &entry_idx = self.hits.get(index)?;
        self.entries.get(entry_idx)
    }

    fn active_hit_index(&self) -> usize {
        self.hits
            .iter()
            .position(|&i| self.entries.get(i).is_some_and(|e| e.name == self.active))
            .unwrap_or(0)
    }

    fn row<'a>(&self, entry: &'a ThemeEntry, query: &str, ranker: &mut Ranker) -> Row<'a> {
        let matched = ranker.match_positions(&entry.name, query);
        let mut spans: Vec<Span<'a>> = entry
            .name
            .char_indices()
            .enumerate()
            .map(|(i, (at, ch))| {
                let role = match matched.binary_search(&i) {
                    Ok(_) => Role::Match,
                    Err(_) => Role::Text,
                };
                Span::new(&entry.name[at..at + ch.len_utf8()], role)
            })
            .collect();
        let pad = self.name_cols.saturating_sub(entry.name.chars().count()) + NAME_GAP;
        spans.push(Span::new(" ".repeat(pad), Role::Text));
        if entry.name == self.active {
            spans.push(Span::new(
                format!("{} (active)", entry.description),
                Role::Muted,
            ));
        } else {
            spans.push(Span::new(entry.description, Role::Muted));
        }
        Row {
            spans,
            ..Row::default()
        }
    }
}

impl PickerSource for ThemesSource {
    fn title(&self) -> &'static str {
        "Themes"
    }

    fn count(&self) -> String {
        count_of(self.hits.len(), self.entries.len())
    }

    fn len(&self) -> usize {
        self.hits.len()
    }

    fn display_state(&self, _query: &str) -> DisplayState {
        DisplayState::Ready
    }

    fn keys(&self) -> &'static [KeyHint<'static>] {
        THEME_KEYS
    }

    fn filter(&mut self, query: &str) {
        let ranker = &mut self.ranker;
        let mut scored: Vec<(bool, i32, usize)> = self
            .entries
            .iter()
            .enumerate()
            .filter_map(|(i, entry)| {
                if let Some(score) = ranker.score(&entry.name, query) {
                    return Some((true, score, i));
                }
                ranker
                    .score(entry.description, query)
                    .map(|score| (false, score, i))
            })
            .collect();
        scored.sort_by_key(|&(name, score, _)| std::cmp::Reverse((name, score)));
        self.hits = scored.into_iter().map(|(_, _, i)| i).collect();
    }

    fn rows(&self, range: Range<usize>, query: &str) -> Vec<Row<'_>> {
        let mut ranker = Ranker::new();
        self.hits
            .iter()
            .skip(range.start)
            .take(range.len())
            .filter_map(|&i| self.entries.get(i))
            .map(|entry| self.row(entry, query, &mut ranker))
            .collect()
    }

    fn accept(&self, index: usize) -> Option<HostRequest> {
        let entry = self.selected_entry(index)?;
        Some(HostRequest::ApplyTheme {
            name: entry.name.clone(),
            save: false,
        })
    }

    fn save(&self, index: usize) -> Option<HostRequest> {
        let entry = self.selected_entry(index)?;
        Some(HostRequest::ApplyTheme {
            name: entry.name.clone(),
            save: true,
        })
    }

    fn on_select(&self, index: usize) -> Option<HostRequest> {
        let entry = self.selected_entry(index)?;
        Some(HostRequest::PreviewTheme(entry.name.clone()))
    }

    fn on_cancel(&self) -> Option<HostRequest> {
        Some(HostRequest::RestoreTheme)
    }
}

impl Picker {
    /// Opens the theme picker with `entries`, pre-selecting `active`.
    pub(crate) fn open_themes(&mut self, entries: Vec<ThemeEntry>, active: &str) {
        self.worker.cancel_grep();
        self.show(
            THEMES_COMMAND,
            ThemesSource::new(entries, active.to_owned()),
        );
        self.refilter();
        self.selected = self
            .source_as::<ThemesSource>()
            .map_or(0, ThemesSource::active_hit_index);
    }

    /// Emits any live-preview request for the currently highlighted row.
    pub(super) fn notify_selection(&self, cx: &mut PluginContext<'_>) {
        if let Some(request) = self
            .source
            .as_ref()
            .and_then(|s| s.on_select(self.selected))
        {
            cx.request(request);
        }
    }

    /// Closes the picker and emits any cancel/restore request from the source.
    pub(super) fn cancel(&mut self, cx: &mut PluginContext<'_>) {
        let request = self.source.as_ref().and_then(|s| s.on_cancel());
        self.close();
        if let Some(request) = request {
            cx.request(request);
        }
    }

    /// Moves selection by `delta` and notifies the host when the selection changed.
    pub(super) fn move_and_notify(&mut self, delta: isize, cx: &mut PluginContext<'_>) {
        let before = self.selected;
        self.move_selection(delta);
        if self.selected != before {
            self.notify_selection(cx);
        }
    }

    /// Refilters the active source and notifies the host for the newly highlighted item.
    pub(super) fn refilter_and_notify(&mut self, cx: &mut PluginContext<'_>) {
        self.refilter();
        self.notify_selection(cx);
    }
}
