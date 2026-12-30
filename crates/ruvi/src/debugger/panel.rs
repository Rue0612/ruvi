//! The panel: the variables, the calls and the breakpoints.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};

use ruvi_core::breakpoints::Breakpoint;
use ruvi_core::debug_view::{DebugInk, DebugLine};
use ruvi_core::editor::PlacedBreakpoint;
use ruvi_protocols::dap::types::{StackFrame, Variable};
use ruvi_protocols::dap::worker::Stop;

/// The groups of variables to show. The others, such as the registers, are
/// about the machine and not about the program.
const SCOPES: [&str; 2] = [LOCAL, "Static"];
const LOCAL: &str = "Local";
/// The entry that shows a value without the way Rust shows it.
const RAW: &str = "[raw]";
/// Widest name that moves the values of its neighbors to the right.
const NAME_COLS: usize = 16;
/// Longest value next to the code.
const INLINE_CHARS: usize = 40;

/// The names from a group to a variable in it.
type VariablePath = Vec<String>;

/// The program while it is stopped.
#[derive(Debug)]
pub(super) struct Stopped {
    pub(super) stop: Stop,
    /// The parts of what was opened, by reference.
    parts: BTreeMap<i64, Vec<Variable>>,
}

impl Stopped {
    pub(super) fn new(stop: Stop) -> Self {
        let mut stopped = Self {
            stop,
            parts: BTreeMap::new(),
        };
        stopped.keep_locals();
        stopped
    }

    /// Keeps the variables that came with the current call.
    pub(super) fn keep_locals(&mut self) {
        let view = &self.stop.view;
        if let Some(scope) = view.scopes.first() {
            let locals = view.locals.clone();
            self.parts.insert(scope.variables_reference, locals);
        }
    }

    pub(super) fn keep_parts(&mut self, reference: i64, variables: Vec<Variable>) {
        self.parts.insert(reference, variables);
    }

    /// The current call.
    pub(super) fn frame(&self) -> Option<&StackFrame> {
        self.stop.frames.get(self.stop.view.index)
    }

    /// The file and the 0-based row of `frame`.
    pub(super) fn place(frame: &StackFrame) -> Option<(&Path, usize)> {
        let path = frame.source.as_ref()?.path.as_deref()?;
        let row = usize::try_from(frame.line).ok()?.checked_sub(1)?;
        Some((path, row))
    }
}

/// What a line of the panel does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Entry {
    /// Nothing: a title, or a value without parts.
    Text,
    /// Shows or hides the parts of a group or a variable.
    Variable(VariablePath),
    /// Shows the variables of this call.
    Call(usize),
    /// Shows or hides the calls outside the project.
    Others,
    /// Goes to a breakpoint.
    Breakpoint(PathBuf, usize),
}

/// What is open in the panel, kept from one stop to the next.
#[derive(Debug)]
pub(super) struct Panel {
    open: BTreeSet<VariablePath>,
    others: bool,
}

impl Default for Panel {
    fn default() -> Self {
        Self {
            open: BTreeSet::from([vec![LOCAL.to_owned()]]),
            others: false,
        }
    }
}

/// The lines of the panel, and what is missing to show all of them.
#[derive(Debug, Default)]
pub(super) struct Lines {
    pub(super) lines: Vec<(DebugLine, Entry)>,
    /// References of the open variables whose parts were not read yet.
    pub(super) wanted: Vec<i64>,
}

fn line(pieces: Vec<(DebugInk, String)>) -> DebugLine {
    DebugLine {
        pieces,
        ..DebugLine::default()
    }
}

impl Lines {
    fn add(&mut self, pieces: Vec<(DebugInk, String)>, entry: Entry) {
        self.lines.push((line(pieces), entry));
    }

    fn title(&mut self, name: &str) {
        if !self.lines.is_empty() {
            self.add(Vec::new(), Entry::Text);
        }
        self.add(vec![(DebugInk::Heading, format!(" {name}"))], Entry::Text);
    }
}

const fn marker(open: bool) -> char {
    if open { '\u{25be}' } else { '\u{25b8}' }
}

/// `main.rs:3` for the 0-based `row`.
pub(super) fn place(path: &Path, row: usize) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    format!("{}:{}", name.to_string_lossy(), row + 1)
}

/// The last names of a function: `add` for `demo::math::add::<i32>`, and
/// `add::{closure#0}` for what is inside it.
pub(super) fn short_name(name: &str) -> &str {
    let mut depth = 0_usize;
    let mut parts = Vec::new();
    let bytes = name.as_bytes();
    for (at, &byte) in bytes.iter().enumerate() {
        match byte {
            b'<' | b'{' | b'(' => depth += 1,
            // The arrow of a function's type.
            b'>' if at > 0 && bytes[at - 1] == b'-' => {}
            b'>' | b'}' | b')' => depth = depth.saturating_sub(1),
            b':' if depth == 0 && bytes.get(at + 1) == Some(&b':') => parts.push(at + 2),
            _ => {}
        }
    }
    let named = |&at: &usize| !name[at..].starts_with(['{', '<']);
    let start = parts.iter().rev().copied().find(|at| named(at));
    let short = &name[start.unwrap_or(0)..];
    // The types it was made for.
    let end = short.find("::<").unwrap_or(short.len());
    if short[end..].contains("::{") {
        short
    } else {
        &short[..end]
    }
}

impl Panel {
    pub(super) fn toggle(&mut self, path: VariablePath) {
        if !self.open.remove(&path) {
            self.open.insert(path);
        }
    }

    pub(super) const fn toggle_others(&mut self) {
        self.others = !self.others;
    }

    pub(super) fn is_open(&self, path: &VariablePath) -> bool {
        self.open.contains(path)
    }

    /// Lays the panel out. `root` is the project's folder.
    pub(super) fn lines(
        &self,
        stopped: Option<&Stopped>,
        breakpoints: &[PlacedBreakpoint<'_>],
        root: &Path,
    ) -> Lines {
        let mut lines = Lines::default();
        if let Some(stopped) = stopped {
            lines.title("Variables");
            self.add_scopes(stopped, &mut lines);
            lines.title("Stack");
            self.add_calls(stopped, root, &mut lines);
        }
        lines.title("Breakpoints");
        for placed in breakpoints {
            add_breakpoint(placed, &mut lines);
        }
        if breakpoints.is_empty() {
            lines.add(vec![(DebugInk::Faint, "  none".to_owned())], Entry::Text);
        }
        lines
    }

    fn add_scopes(&self, stopped: &Stopped, lines: &mut Lines) {
        let scopes = stopped.stop.view.scopes.iter();
        for scope in scopes.filter(|scope| SCOPES.contains(&scope.name.as_str())) {
            let path = vec![scope.name.clone()];
            let open = self.is_open(&path);
            let name = format!("  {} {}", marker(open), scope.name);
            lines.add(vec![(DebugInk::Group, name)], Entry::Variable(path.clone()));
            if open {
                self.add_parts(stopped, scope.variables_reference, &path, lines);
            }
        }
    }

    fn add_parts(&self, stopped: &Stopped, reference: i64, path: &VariablePath, out: &mut Lines) {
        let Some(parts) = stopped.parts.get(&reference) else {
            out.wanted.push(reference);
            return;
        };
        // An empty value, such as `()`, can come without a name.
        let parts = parts
            .iter()
            .filter(|part| part.name != RAW && !part.name.is_empty());
        let lengths = parts.clone().map(|part| part.name.chars().count());
        let cols = lengths.filter(|&n| n <= NAME_COLS).max().unwrap_or(0);
        let indent = " ".repeat(2 * path.len());
        for part in parts {
            let mut own = path.clone();
            own.push(part.name.clone());
            let has_parts = part.variables_reference > 0;
            let open = has_parts && self.is_open(&own);
            let mark = if has_parts { marker(open) } else { ' ' };
            let pieces = vec![
                (DebugInk::Faint, format!("{indent}{mark} ")),
                (DebugInk::Plain, format!("{:cols$} ", part.name)),
                (DebugInk::Value, format!("= {}", part.value)),
            ];
            let entry = if has_parts {
                Entry::Variable(own.clone())
            } else {
                Entry::Text
            };
            out.add(pieces, entry);
            if open {
                self.add_parts(stopped, part.variables_reference, &own, out);
            }
        }
    }

    fn add_calls(&self, stopped: &Stopped, root: &Path, lines: &mut Lines) {
        let mut hidden = 0;
        for (index, frame) in stopped.stop.frames.iter().enumerate() {
            let at = Stopped::place(frame);
            let own = at.is_some_and(|(path, _)| path.starts_with(root));
            let current = index == stopped.stop.view.index;
            if !own && !current && !self.others {
                hidden += 1;
                continue;
            }
            let ink = if own {
                DebugInk::Plain
            } else {
                DebugInk::Faint
            };
            let call = DebugLine {
                pieces: vec![(ink, format!("  {}", short_name(&frame.name)))],
                right: at.map(|(path, row)| place(path, row)).unwrap_or_default(),
                current,
            };
            lines.lines.push((call, Entry::Call(index)));
        }
        if hidden > 0 || self.others {
            let what = if self.others {
                format!("  {} hide the calls outside the project", marker(true))
            } else {
                format!("  {} {hidden} outside the project", marker(false))
            };
            lines.add(vec![(DebugInk::Faint, what)], Entry::Others);
        }
    }
}

fn add_breakpoint(placed: &PlacedBreakpoint<'_>, lines: &mut Lines) {
    let entry = || Entry::Breakpoint(placed.path.to_owned(), placed.row);
    let kind = placed.breakpoint.kind();
    let pieces = vec![
        (DebugInk::Breakpoint(kind), format!("  {} ", kind.sign())),
        (DebugInk::Plain, place(placed.path, placed.row)),
    ];
    lines.add(pieces, entry());
    let Breakpoint {
        condition,
        hits,
        message,
    } = placed.breakpoint;
    let details = [("if", condition), ("hits", hits), ("print", message)];
    for (word, text) in details {
        if let Some(text) = text {
            lines.add(
                vec![(DebugInk::Faint, format!("    {word} {text}"))],
                Entry::Text,
            );
        }
    }
}

const fn is_word(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_' || !ch.is_ascii()
}

/// Whether `text` has `word` with no letter next to it.
fn has_word(text: &str, word: &str) -> bool {
    text.match_indices(word).any(|(at, _)| {
        let (before, after) = (&text[..at], &text[at + word.len()..]);
        !before.ends_with(is_word) && !after.starts_with(is_word)
    })
}

/// The values to show next to the code of a function: each
/// variable at the first line of the function that names it. `rows` ends at
/// the stop, and `line` gives the text of a row.
pub(super) fn inline_values(
    function: &str,
    locals: &[Variable],
    rows: RangeInclusive<usize>,
    line: impl Fn(usize) -> String,
) -> BTreeMap<usize, String> {
    let mut found: BTreeMap<usize, String> = BTreeMap::new();
    let name = short_name(function).split("::").next().unwrap_or_default();
    let start = format!("fn {name}");
    let Some(first) = rows.clone().rev().find(|&at| has_word(&line(at), &start)) else {
        return found;
    };
    let text: Vec<String> = (first..*rows.end()).map(line).collect();
    for local in locals {
        // What follows `//` only talks about it.
        let names = |text: &String| {
            let code = text.split("//").next().unwrap_or_default();
            has_word(code, &local.name)
        };
        let Some(at) = text.iter().position(names) else {
            continue;
        };
        let mut value: String = local.value.chars().take(INLINE_CHARS).collect();
        if value.len() < local.value.len() {
            value.push('\u{2026}');
        }
        let shown = found.entry(first + at).or_default();
        if !shown.is_empty() {
            shown.push_str(", ");
        }
        shown.push_str(&local.name);
        shown.push_str(" = ");
        shown.push_str(&value);
    }
    found
}

#[cfg(test)]
#[path = "panel_tests.rs"]
mod tests;
