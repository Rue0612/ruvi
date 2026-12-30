//! What a run shows on the screen.

use std::collections::BTreeMap;
use std::path::Path;

use ropey::Rope;
use ruvi_core::debug_view::{DebugStop, DebugView};
use ruvi_core::editor::{BufferId, EditorState};
use ruvi_core::file_lines::line_count;
use ruvi_core::list_scroll::list_scroll;
use ruvi_core::tx::BufferVersion;
use ruvi_modal::KeymapRegistry;
use ruvi_protocols::dap::types::Variable;

use super::inline::{RowValues, inline_values};
use super::output::Output;
use super::panel::{Entry, short_name};
use super::run::Run;
use super::screen::DebugScreen;
use super::stopped::{LOCAL, Stopped};
use super::{
    CONTINUE, PAUSE, STEP_INTO, STEP_OUT, STEP_OVER, STOP, TOGGLE_BREAKPOINT, TOGGLE_PANEL, key_of,
};

#[cfg(test)]
pub(super) mod metrics {
    use std::cell::Cell;

    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub(crate) struct Counts {
        pub(crate) real_path: usize,
        pub(crate) buffer_of_file: usize,
        pub(crate) panel_lines: usize,
        pub(crate) inline_values: usize,
        pub(crate) breakpoint_sync: usize,
    }

    thread_local! {
        static REAL_PATH: Cell<usize> = const { Cell::new(0) };
        static BUFFER_OF_FILE: Cell<usize> = const { Cell::new(0) };
        static PANEL_LINES: Cell<usize> = const { Cell::new(0) };
        static INLINE_VALUES: Cell<usize> = const { Cell::new(0) };
        static BREAKPOINT_SYNC: Cell<usize> = const { Cell::new(0) };
    }

    pub(crate) fn reset() {
        REAL_PATH.with(|c| c.set(0));
        BUFFER_OF_FILE.with(|c| c.set(0));
        PANEL_LINES.with(|c| c.set(0));
        INLINE_VALUES.with(|c| c.set(0));
        BREAKPOINT_SYNC.with(|c| c.set(0));
    }

    pub(crate) fn snapshot() -> Counts {
        Counts {
            real_path: REAL_PATH.with(Cell::get),
            buffer_of_file: BUFFER_OF_FILE.with(Cell::get),
            panel_lines: PANEL_LINES.with(Cell::get),
            inline_values: INLINE_VALUES.with(Cell::get),
            breakpoint_sync: BREAKPOINT_SYNC.with(Cell::get),
        }
    }

    pub(in super::super) fn record_real_path() {
        REAL_PATH.with(|c| c.set(c.get() + 1));
    }

    pub(in super::super) fn record_buffer_of_file() {
        BUFFER_OF_FILE.with(|c| c.set(c.get() + 1));
    }

    pub(in super::super) fn record_panel_lines() {
        PANEL_LINES.with(|c| c.set(c.get() + 1));
    }

    pub(in super::super) fn record_inline_values() {
        INLINE_VALUES.with(|c| c.set(c.get() + 1));
    }

    pub(in super::super) fn record_breakpoint_sync() {
        BREAKPOINT_SYNC.with(|c| c.set(c.get() + 1));
    }
}

/// Composite revision key for [`Run`] view inputs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct RunRevision {
    pub(super) run: u64,
    pub(super) output: u64,
    pub(super) panel: u64,
    pub(super) shown: Option<bool>,
}

/// Result of checking whether the debugger view needs updating.
pub(super) enum ViewUpdate {
    Unchanged,
    Changed(Option<DebugView>),
}

/// Composite cache key gating [`super::screen::DebugScreen::view`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ViewKey {
    pub(super) run: RunRevision,
    pub(super) screen: u64,
    pub(super) focused: bool,
    pub(super) selected: usize,
    pub(super) top: usize,
    pub(super) breakpoints: u64,
    pub(super) keymap: u64,
    pub(super) panel_height: Option<u16>,
    pub(super) stop_buffer_id: Option<BufferId>,
    pub(super) stop_buffer_version: Option<BufferVersion>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct StopBufferKey {
    stop_revision: u64,
    frame_index: usize,
    buffers_revision: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct StopCacheKey {
    stop_revision: u64,
    frame_index: usize,
    stop_buffer_id: Option<BufferId>,
    stop_buffer_version: Option<BufferVersion>,
    panic_output_revision: Option<u64>,
}

/// Cached stop buffer lookup and computed [`DebugStop`] (including inline values).
#[derive(Debug, Default)]
pub(super) struct StopCache {
    buffer: Option<(StopBufferKey, Option<BufferId>)>,
    stop: Option<(StopCacheKey, Option<DebugStop>)>,
}

const PANEL_HINTS: &str = "j/k move · Enter open · w watch · Esc back to the code";
const PANIC: &str = "panic";
const SEPARATOR: &str = " · ";
/// How far over the stop a function's first line is looked for.
const FUNCTION_ROWS: usize = 2000;

/// A command and its name in the hints.
type Hint = (&'static str, &'static str);
const HIDE: Hint = (TOGGLE_PANEL, "hide panel");
const SHOW: Hint = (TOGGLE_PANEL, "show panel");
const STOPPED: [Hint; 4] = [
    (CONTINUE, "go on"),
    (STEP_OVER, "over"),
    (STEP_INTO, "into"),
    (STEP_OUT, "out"),
];
const RUNNING: [Hint; 2] = [(PAUSE, "pause"), (STOP, "stop")];
const ENDED: [Hint; 1] = [(CONTINUE, "run again")];

/// How the key of `action` shows: `F5` for `<F5>`.
fn key(action: &str, registry: &KeymapRegistry) -> Option<String> {
    let key = key_of(action, registry)?;
    let single = key.strip_prefix('<').and_then(|key| key.strip_suffix('>'));
    match single {
        Some(single) if !single.contains('<') => Some(single.to_owned()),
        _ => Some(key),
    }
}

fn hint((action, name): Hint, registry: &KeymapRegistry) -> Option<String> {
    Some(format!("{} {name}", key(action, registry)?))
}

/// The command whose hint is at column `col` of `hints`.
pub(super) fn hint_at(hints: &str, col: usize, registry: &KeymapRegistry) -> Option<&'static str> {
    let mut start = 0;
    let shown = hints.split(SEPARATOR).find(|shown| {
        let end = start + shown.chars().count();
        let inside = (start..end).contains(&col);
        start = end + SEPARATOR.chars().count();
        inside
    })?;
    let hide = [HIDE, SHOW];
    let mut all = STOPPED.iter().chain(&RUNNING).chain(&ENDED).chain(&hide);
    let found = all.find(|&&known| hint(known, registry).as_deref() == Some(shown));
    found.map(|&(action, _)| action)
}

/// The values next to the code of the current call.
fn compute_stop(
    stopped: &Stopped,
    output: &Output,
    editor: &EditorState,
    buffer_id: Option<BufferId>,
) -> Option<DebugStop> {
    let frame = stopped.frame()?;
    let (_, row) = Stopped::place(frame)?;
    let buffer = buffer_id.and_then(|id| editor.buffer(id))?;
    Some(DebugStop {
        path: buffer.path()?.clone(),
        row,
        problem: stopped.panicked().then(|| {
            let message = output.panic_message();
            message.map_or_else(|| PANIC.to_owned(), |message| format!("{PANIC}: {message}"))
        }),
        values: values(stopped, &frame.name, buffer.rope(), row),
    })
}

fn values(
    stopped: &Stopped,
    function: &str,
    rope: &Rope,
    row: usize,
) -> BTreeMap<usize, RowValues> {
    // The file can be shorter than when it was built.
    if row >= line_count(rope) {
        return BTreeMap::new();
    }
    let first = row.saturating_sub(FUNCTION_ROWS);
    let locals = &stopped.stop.view.locals;
    let changed = |local: &Variable| {
        let path = vec![LOCAL.to_owned(), local.name.clone()];
        stopped.changed(&path, &local.value)
    };
    let line = |row| rope.line(row).to_string();
    #[cfg(test)]
    metrics::record_inline_values();
    inline_values(function, locals, changed, first..=row, line)
}

impl Run {
    pub(super) const fn view_revision(&self) -> RunRevision {
        RunRevision {
            run: self.revision,
            output: self.output.revision(),
            panel: self.panel.revision(),
            shown: self.shown,
        }
    }

    pub(super) const fn has_debugger(&self) -> bool {
        #[cfg(test)]
        if matches!(self.phase, super::run::Phase::Mock(_)) {
            return true;
        }
        matches!(self.phase, super::run::Phase::On(_))
    }

    pub(super) const fn bump_revision(&mut self) {
        self.revision = self.revision.wrapping_add(1);
    }

    pub(super) const fn stop_revision(&self) -> u64 {
        self.stop_revision
    }

    pub(super) const fn bump_stop_revision(&mut self) {
        self.stop_revision = self.stop_revision.wrapping_add(1);
        self.bump_revision();
    }

    pub(super) fn set_shown(&mut self, shown: Option<bool>) {
        if self.shown != shown {
            self.shown = shown;
            self.bump_revision();
        }
    }

    pub(super) fn set_off(&mut self) {
        self.phase = super::run::Phase::Off;
        self.synced_breakpoints = None;
        self.bump_revision();
    }

    /// Where the program stopped and why, in a few words.
    pub(super) fn stop_status(&self) -> String {
        let Some(stopped) = &self.stopped else {
            return String::new();
        };
        let Some(frame) = stopped.frame() else {
            return "Stopped".to_owned();
        };
        let place = Stopped::place(frame);
        let at = place.map_or_else(
            || format!("{} in {}", stopped.verb(), short_name(&frame.name)),
            |(_, row)| format!("{} at line {}", stopped.verb(), row + 1),
        );
        if stopped.panicked() {
            return at;
        }
        let points = place.and_then(|(path, _)| self.sent.get(path));
        let point = points.and_then(|points| points.iter().find(|p| p.line == frame.line));
        let why = match stopped.stop.reason.as_str() {
            "breakpoint" => point.and_then(|p| {
                let hits = p.hit_condition.as_ref().map(|hits| format!("hits {hits}"));
                p.condition.clone().or(hits)
            }),
            "step" => None,
            _ => stopped.stop.description.clone(),
        };
        why.map_or_else(|| at.clone(), |why| format!("{at}: {why}"))
    }

    /// Resolves the open buffer for the current stop, caching the lookup across
    /// unchanged stops, frames, and open-buffer revisions.
    pub(super) fn stop_buffer(
        &mut self,
        editor: &EditorState,
    ) -> (Option<BufferId>, Option<BufferVersion>) {
        let Some(stopped) = self.stopped.as_ref() else {
            return (None, None);
        };
        let key = StopBufferKey {
            stop_revision: self.stop_revision(),
            frame_index: stopped.stop.view.index,
            buffers_revision: editor.buffers_revision(),
        };
        let buffer_id = if let Some((cached_key, cached_id)) = self.stop_cache.buffer
            && cached_key == key
        {
            cached_id
        } else {
            let id = stopped
                .frame()
                .and_then(Stopped::place)
                .and_then(|(path, _)| {
                    #[cfg(test)]
                    metrics::record_buffer_of_file();
                    editor.buffer_of_file(path)
                });
            self.stop_cache.buffer = Some((key, id));
            id
        };
        let version = buffer_id
            .and_then(|id| editor.buffer(id))
            .map(ruvi_core::buffer::Buffer::version);
        (buffer_id, version)
    }

    fn cached_stop(&mut self, editor: &EditorState) -> Option<DebugStop> {
        let (stop_buffer_id, stop_buffer_version) = self.stop_buffer(editor);
        let stopped = self.stopped.as_ref()?;
        let key = StopCacheKey {
            stop_revision: self.stop_revision(),
            frame_index: stopped.stop.view.index,
            stop_buffer_id,
            stop_buffer_version,
            panic_output_revision: stopped.panicked().then(|| self.output.revision()),
        };
        if let Some((cached_key, cached_stop)) = &self.stop_cache.stop
            && *cached_key == key
        {
            return cached_stop.clone();
        }
        let computed = compute_stop(stopped, &self.output, editor, stop_buffer_id);
        self.stop_cache.stop = Some((key, computed.clone()));
        computed
    }

    /// The keys that make sense now, as the user set them.
    fn hints(&self, registry: &KeymapRegistry) -> String {
        let actions: &[Hint] = if self.stopped.is_some() {
            &STOPPED
        } else if self.is_on() {
            &RUNNING
        } else {
            &ENDED
        };
        let hide = if self.shown == Some(true) { HIDE } else { SHOW };
        let actions = actions.iter().copied().chain([hide]);
        let mut hints: Vec<String> = actions.filter_map(|known| hint(known, registry)).collect();
        // What comes before the last letter opens the list of the other keys.
        if let Some(mut more) = key(TOGGLE_BREAKPOINT, registry)
            && more.pop().is_some_and(char::is_alphabetic)
            && !more.is_empty()
        {
            hints.push(format!("{more} more"));
        }
        hints.join(SEPARATOR)
    }

    /// The screen, and what each line of its panel does. `None` before the
    /// first run and once the panel of an ended one is hidden.
    pub(super) fn view(
        &mut self,
        editor: &EditorState,
        registry: &KeymapRegistry,
        focused: bool,
    ) -> Option<(DebugView, Vec<Entry>)> {
        let shown = self.shown == Some(true);
        if !shown && !self.is_on() {
            return None;
        }
        let (panel, entries) = if shown {
            let root = self.root().unwrap_or(Path::new("/")).to_owned();
            let lines = self
                .panel
                .lines(self.stopped.as_ref(), &editor.breakpoints(), &root);
            self.read_parts(lines.wanted);
            let (lines, entries) = lines.lines.into_iter().unzip();
            (Some(lines), entries)
        } else {
            (None, Vec::new())
        };
        let view = DebugView {
            panel,
            panel_top: 0,
            selected: None,
            output: if shown {
                self.output.shown()
            } else {
                Vec::new()
            },
            stop: self.cached_stop(editor),
            status: self.status.clone(),
            hints: if focused {
                PANEL_HINTS.to_owned()
            } else {
                self.hints(registry)
            },
        };
        Some((view, entries))
    }
}

impl DebugScreen {
    fn view_key(&mut self, editor: &EditorState, registry: &KeymapRegistry) -> ViewKey {
        let (stop_buffer_id, stop_buffer_version) = self.run.stop_buffer(editor);
        ViewKey {
            run: self.run.view_revision(),
            screen: self.revision,
            focused: self.focused,
            selected: self.selected,
            top: self.top,
            breakpoints: editor.breakpoints_revision(),
            keymap: registry.revision(),
            panel_height: editor.shown_debug_areas().panel.map(|panel| panel.height),
            stop_buffer_id,
            stop_buffer_version,
        }
    }

    /// Rebuilds the view only when one of its inputs changed since the last
    /// call.
    pub(super) fn view_if_changed(
        &mut self,
        editor: &EditorState,
        registry: &KeymapRegistry,
    ) -> ViewUpdate {
        let key = self.view_key(editor, registry);
        if self.last_view_key == Some(key) {
            return ViewUpdate::Unchanged;
        }
        ViewUpdate::Changed(self.view(editor, registry))
    }

    /// What the debugger shows now. `rows` is the height of the panel.
    pub(super) fn view(
        &mut self,
        editor: &EditorState,
        registry: &KeymapRegistry,
    ) -> Option<DebugView> {
        let Some((mut view, entries)) = self.run.view(editor, registry, self.focused) else {
            self.focused = false;
            self.last_view_key = Some(self.view_key(editor, registry));
            return None;
        };
        let before = std::mem::replace(&mut self.entries, entries);
        // The selected line can be somewhere else now.
        if let Some(entry) = before.get(self.selected)
            && let Some(at) = self.entries.iter().position(|new| new == entry)
            && self.entries.get(self.selected) != Some(entry)
        {
            self.selected = at;
        }
        let total = self.entries.len();
        self.selected = self.selected.min(total.saturating_sub(1));
        let rows = editor.shown_debug_areas().panel;
        let rows = rows.map_or(total, |panel| usize::from(panel.height));
        self.top = if self.focused {
            list_scroll(self.top, self.selected, total, rows, 0)
        } else {
            self.top.min(total.saturating_sub(rows))
        };
        view.panel_top = self.top;
        view.selected = self.focused.then_some(self.selected);
        self.last_view_key = Some(self.view_key(editor, registry));
        Some(view)
    }
}
