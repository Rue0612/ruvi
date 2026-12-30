//! The panel: the variables, the calls and the breakpoints.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use ruvi_core::breakpoints::Breakpoint;
use ruvi_core::debug_view::{DebugInk, DebugLine};
use ruvi_core::editor::PlacedBreakpoint;
use ruvi_protocols::dap::types::Variable;

use super::stopped::{Found, LOCAL, Stopped, VariablePath};
use super::watch::{VALUE, WATCH, key_in, variable_of, written};

/// The groups of variables to show. The others, such as the registers, are
/// about the machine and not about the program.
const SCOPES: [&str; 2] = [LOCAL, "Static"];
/// The entry that shows a value without the way Rust shows it.
const RAW: &str = "[raw]";
/// Widest name that moves the values of its neighbors to the right.
const NAME_COLS: usize = 16;
/// Shown for a watched variable that the current call doesn't have.
const NOT_HERE: &str = "not in this call";
const READING: &str = "\u{2026}";

/// What a line of the panel does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Entry {
    /// Nothing: a title, or an empty line.
    Text,
    /// A variable without parts, or a watched one that isn't here.
    Value(VariablePath),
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
    /// The variables the user watches.
    watched: Vec<VariablePath>,
    revision: u64,
}

impl Default for Panel {
    fn default() -> Self {
        Self {
            open: BTreeSet::from([vec![LOCAL.to_owned()]]),
            others: false,
            watched: Vec::new(),
            revision: 0,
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

/// The columns that names take, so the values start together.
fn name_cols<'a>(names: impl Iterator<Item = &'a str>) -> usize {
    let lengths = names.map(|name| name.chars().count());
    lengths.filter(|&n| n <= NAME_COLS).max().unwrap_or(0)
}

fn value_ink(stopped: &Stopped, path: &VariablePath, variable: &Variable) -> DebugInk {
    if stopped.changed(path, &variable.value) {
        DebugInk::Changed
    } else {
        DebugInk::Value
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
    pub(super) const fn revision(&self) -> u64 {
        self.revision
    }

    pub(super) fn toggle(&mut self, path: VariablePath) {
        if !self.open.remove(&path) {
            self.open.insert(path);
        }
        self.revision = self.revision.wrapping_add(1);
    }

    pub(super) const fn toggle_others(&mut self) {
        self.others = !self.others;
        self.revision = self.revision.wrapping_add(1);
    }

    pub(super) fn is_open(&self, path: &VariablePath) -> bool {
        self.open.contains(path)
    }

    /// Watches the variable at `path`, or no longer.
    pub(super) fn toggle_watch(&mut self, path: VariablePath) {
        if let Some(at) = self.watched.iter().position(|watched| *watched == path) {
            self.watched.remove(at);
        } else {
            self.watched.push(path);
        }
        self.revision = self.revision.wrapping_add(1);
    }

    pub(super) fn is_watched(&self, path: &VariablePath) -> bool {
        self.watched.contains(path)
    }

    /// Lays the panel out. `root` is the project's folder.
    pub(super) fn lines(
        &self,
        stopped: Option<&Stopped>,
        breakpoints: &[PlacedBreakpoint<'_>],
        root: &Path,
    ) -> Lines {
        #[cfg(test)]
        super::view::metrics::record_panel_lines();
        let mut lines = Lines::default();
        if let Some(stopped) = stopped {
            lines.title("Variables");
            self.add_scopes(stopped, &mut lines);
            self.add_watched(stopped, &mut lines);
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
                self.add_parts(stopped, scope.variables_reference, (&path, 1), lines);
            }
        }
    }

    fn add_watched(&self, stopped: &Stopped, lines: &mut Lines) {
        if self.watched.is_empty() {
            return;
        }
        lines.title(WATCH);
        let names: Vec<String> = self.watched.iter().map(|path| written(path)).collect();
        let cols = name_cols(names.iter().map(String::as_str));
        for (path, name) in self.watched.iter().zip(&names) {
            let key = key_in(WATCH, path);
            let why = match stopped.find(path) {
                Found::Variable(variable) => {
                    self.add_variable(stopped, (name, cols), variable, (key, 1), lines);
                    continue;
                }
                Found::NotRead(reference) => {
                    lines.wanted.push(reference);
                    READING
                }
                Found::Missing => NOT_HERE,
            };
            let pieces = vec![(DebugInk::Faint, format!("    {name:cols$} {why}"))];
            lines.add(pieces, Entry::Value(key));
        }
    }

    /// The type of the variable at `path`, and the lines with its parts or its
    /// value. `None` when the current call doesn't have it.
    pub(super) fn value_lines(
        &self,
        stopped: &Stopped,
        path: &VariablePath,
    ) -> Option<(String, Lines)> {
        let mut lines = Lines::default();
        let variable = match stopped.find(path) {
            Found::Variable(variable) => variable,
            Found::NotRead(reference) => {
                lines.wanted.push(reference);
                return Some((READING.to_owned(), lines));
            }
            Found::Missing => return None,
        };
        let key = key_in(VALUE, path);
        if variable.variables_reference > 0 {
            let reference = variable.variables_reference;
            self.add_parts(stopped, reference, (&key, 0), &mut lines);
        }
        if lines.lines.is_empty() {
            let ink = value_ink(stopped, path, variable);
            let value = vec![(ink, variable.value.clone())];
            lines.add(value, Entry::Value(key));
        }
        Some((variable.kind.clone().unwrap_or_default(), lines))
    }

    /// Adds the parts of the group or variable at the panel's path `key`,
    /// `depth` levels inside.
    fn add_parts(
        &self,
        stopped: &Stopped,
        reference: i64,
        (key, depth): (&VariablePath, usize),
        out: &mut Lines,
    ) {
        let Some(parts) = stopped.parts(reference) else {
            out.wanted.push(reference);
            return;
        };
        // An empty value, such as `()`, can come without a name.
        let parts = parts
            .iter()
            .filter(|part| part.name != RAW && !part.name.is_empty());
        let cols = name_cols(parts.clone().map(|part| part.name.as_str()));
        for part in parts {
            let mut own = key.clone();
            own.push(part.name.clone());
            self.add_variable(stopped, (&part.name, cols), part, (own, depth), out);
        }
    }

    fn add_variable(
        &self,
        stopped: &Stopped,
        (name, cols): (&str, usize),
        variable: &Variable,
        (key, depth): (VariablePath, usize),
        out: &mut Lines,
    ) {
        let has_parts = variable.variables_reference > 0;
        let open = has_parts && self.is_open(&key);
        let mark = if has_parts { marker(open) } else { ' ' };
        let indent = " ".repeat(2 * depth);
        let path = variable_of(&key).unwrap_or_default();
        let value = value_ink(stopped, &path, variable);
        let pieces = vec![
            (DebugInk::Faint, format!("{indent}{mark} ")),
            (DebugInk::Plain, format!("{name:cols$} ")),
            (value, format!("= {}", variable.value)),
        ];
        if !has_parts {
            return out.add(pieces, Entry::Value(key));
        }
        out.add(pieces, Entry::Variable(key.clone()));
        if open {
            let reference = variable.variables_reference;
            self.add_parts(stopped, reference, (&key, depth + 1), out);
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
        waiting,
    } = placed.breakpoint;
    if *waiting {
        let off = "    off since Ruvi closed".to_owned();
        lines.add(vec![(DebugInk::Faint, off)], Entry::Text);
    }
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

/// Whether `ch` can be in a name.
pub(super) const fn is_word(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_' || !ch.is_ascii()
}

#[cfg(test)]
#[path = "panel_tests.rs"]
mod tests;
