//! What a run shows on the screen.

use std::collections::BTreeMap;
use std::path::Path;

use ropey::Rope;
use ruvi_core::debug_view::{DebugStop, DebugView};
use ruvi_core::editor::EditorState;
use ruvi_modal::KeymapRegistry;

use super::panel::{Entry, Stopped, inline_values};
use super::run::Run;
use super::{
    CONTINUE, PAUSE, STEP_INTO, STEP_OUT, STEP_OVER, STOP, TOGGLE_BREAKPOINT, TOGGLE_PANEL, key_of,
};

const PANEL_HINTS: &str = "j/k move · Enter open · Esc back to the code";
const SEPARATOR: &str = " · ";
/// How far over the stop a function's first line is looked for.
const FUNCTION_ROWS: usize = 2000;

/// How the key of `action` shows: `F5` for `<F5>`.
fn key(action: &str, registry: &KeymapRegistry) -> Option<String> {
    let key = key_of(action, registry)?;
    let single = key.strip_prefix('<').and_then(|key| key.strip_suffix('>'));
    match single {
        Some(single) if !single.contains('<') => Some(single.to_owned()),
        _ => Some(key),
    }
}

/// The keys of `actions`, as the user set them.
fn hints(actions: &[(&str, &str)], registry: &KeymapRegistry) -> String {
    let hint = |&(action, name): &(&str, &str)| {
        let key = key(action, registry)?;
        Some(format!("{key} {name}"))
    };
    let mut hints: Vec<String> = actions.iter().filter_map(hint).collect();
    // What comes before the last letter opens the list of the other keys.
    if let Some(mut more) = key(TOGGLE_BREAKPOINT, registry)
        && more.pop().is_some_and(char::is_alphabetic)
        && !more.is_empty()
    {
        hints.push(format!("{more} more"));
    }
    hints.join(SEPARATOR)
}

/// The values next to the code of the current call.
fn stop(stopped: &Stopped, editor: &EditorState) -> Option<DebugStop> {
    let frame = stopped.frame()?;
    let (path, row) = Stopped::place(frame)?;
    // The editor can know the file by another name, such as a link.
    let buffer = editor
        .buffer_of_file(path)
        .and_then(|id| editor.buffer(id))?;
    Some(DebugStop {
        path: buffer.path()?.clone(),
        row,
        values: values(stopped, &frame.name, buffer.rope(), row),
    })
}

fn values(stopped: &Stopped, function: &str, rope: &Rope, row: usize) -> BTreeMap<usize, String> {
    // The file can be shorter than when it was built.
    if row >= rope.len_lines() {
        return BTreeMap::new();
    }
    let first = row.saturating_sub(FUNCTION_ROWS);
    let locals = &stopped.stop.view.locals;
    inline_values(function, locals, first..=row, |row| {
        rope.line(row).to_string()
    })
}

impl Run {
    /// The keys that make sense now.
    fn hints(&self, registry: &KeymapRegistry) -> String {
        let hide = (
            TOGGLE_PANEL,
            if self.shown == Some(true) {
                "hide panel"
            } else {
                "show panel"
            },
        );
        let actions: &[(&str, &str)] = if self.stopped.is_some() {
            &[
                (CONTINUE, "go on"),
                (STEP_OVER, "over"),
                (STEP_INTO, "into"),
                (STEP_OUT, "out"),
                hide,
            ]
        } else if self.is_on() {
            &[(PAUSE, "pause"), (STOP, "stop"), hide]
        } else {
            &[(CONTINUE, "run again"), hide]
        };
        hints(actions, registry)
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
        let root = self.root().unwrap_or(Path::new("/")).to_owned();
        let lines = self
            .panel
            .lines(self.stopped.as_ref(), &editor.breakpoints(), &root);
        if shown {
            self.read_parts(lines.wanted);
        }
        let (lines, entries) = lines.lines.into_iter().unzip();
        let view = DebugView {
            panel: shown.then_some(lines),
            panel_top: 0,
            selected: None,
            output: if shown {
                self.output.shown()
            } else {
                Vec::new()
            },
            stop: self.stopped.as_ref().and_then(|s| stop(s, editor)),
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
