//! What a run shows on the screen.

use std::collections::BTreeMap;
use std::path::Path;

use ropey::Rope;
use ruvi_core::debug_view::{DebugStop, DebugView, OutputView};
use ruvi_core::editor::EditorState;
use ruvi_core::file_lines::line_count;
use ruvi_modal::KeymapRegistry;
use ruvi_protocols::dap::types::Variable;

use super::inline::{RowValues, inline_values};
use super::output::Output;
use super::output_keys::{Focus, output_text_rows};
use super::panel::Entry;
use super::run::Run;
use super::stopped::{LOCAL, Stopped};
use super::{
    CONTINUE, PAUSE, STEP_INTO, STEP_OUT, STEP_OVER, STOP, TOGGLE_BREAKPOINT, TOGGLE_PANEL, key_of,
};

const PANEL_HINTS: &str = "j/k move · Enter open · w watch · Tab output · Esc back";
const OUTPUT_HINTS: &str = "j/k scroll · g/G top/end · w wrap · Tab panel · Esc back";
const OUTPUT_UNWRAPPED_HINTS: &str =
    "j/k scroll · h/l pan · g/G top/end · w wrap · Tab panel · Esc back";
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
fn stop(stopped: &Stopped, output: &Output, editor: &EditorState) -> Option<DebugStop> {
    let frame = stopped.frame()?;
    let (path, row) = Stopped::place(frame)?;
    // The editor can know the file by another name, such as a link.
    let buffer = editor
        .buffer_of_file(path)
        .and_then(|id| editor.buffer(id))?;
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
    inline_values(function, locals, changed, first..=row, line)
}

impl Run {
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
        focus: Focus,
        output_wrap: bool,
        output_hscroll: usize,
    ) -> Option<(DebugView, Vec<Entry>)> {
        let shown = self.shown == Some(true);
        if !shown && !self.is_on() {
            return None;
        }
        let root = self.root().unwrap_or(Path::new("/")).to_owned();
        let lines = self
            .panel
            .lines(self.stopped.as_ref(), &editor.breakpoints(), &root);
        if shown {
            self.read_parts(lines.wanted);
        }
        let (lines, entries) = lines.lines.into_iter().unzip();
        let (output, output_view) = if shown {
            let rows = output_text_rows(editor);
            let slice = self.output.shown(rows);
            let horizontal_offset = if output_wrap || slice.total_lines == 0 {
                0
            } else {
                output_hscroll
            };
            (
                slice.lines,
                OutputView {
                    focused: focus == Focus::Output,
                    wrap: output_wrap,
                    horizontal_offset,
                    total_lines: slice.total_lines,
                    hidden_above: slice.hidden_above,
                    hidden_below: slice.hidden_below,
                },
            )
        } else {
            (Vec::new(), OutputView::default())
        };
        let hints = match focus {
            Focus::Panel => PANEL_HINTS.to_owned(),
            Focus::Output if output_wrap => OUTPUT_HINTS.to_owned(),
            Focus::Output => OUTPUT_UNWRAPPED_HINTS.to_owned(),
            Focus::None => self.hints(registry),
        };
        let view = DebugView {
            panel: shown.then_some(lines),
            panel_top: 0,
            selected: None,
            output,
            output_view,
            stop: self
                .stopped
                .as_ref()
                .and_then(|s| stop(s, &self.output, editor)),
            status: self.status.clone(),
            hints,
        };
        Some((view, entries))
    }
}
