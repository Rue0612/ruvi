//! The program while it is stopped: its calls and what was read of its
//! variables.

use std::collections::BTreeMap;
use std::path::Path;

use ruvi_protocols::dap::types::{StackFrame, Variable};
use ruvi_protocols::dap::worker::{FrameView, Stop};

use super::changes::{Seen, Values};

/// The group of the variables of a call.
pub(super) const LOCAL: &str = "Local";
/// The function where the debugger stops on a panic, as compilers name it.
const PANIC_CALLS: [&str; 2] = ["__rustc::rust_panic", "rust_panic"];

/// The names from a group to a variable in it.
pub(super) type VariablePath = Vec<String>;

/// The program while it is stopped.
#[derive(Debug)]
pub(super) struct Stopped {
    pub(super) stop: Stop,
    /// The call shown first.
    innermost: usize,
    /// The parts of what was opened, by reference.
    parts: BTreeMap<i64, Vec<Variable>>,
    /// The values at the stops before, to show what changed.
    before: Seen,
    /// The values of the calls that were shown at this one.
    now: Seen,
}

/// What is known about a variable that is looked for by its names.
pub(super) enum Found<'a> {
    Variable(&'a Variable),
    /// These parts must be read first.
    NotRead(i64),
    /// The current call doesn't have it.
    Missing,
}

impl Stopped {
    pub(super) fn new(stop: Stop, before: Seen) -> Self {
        let mut stopped = Self {
            innermost: stop.view.index,
            stop,
            parts: BTreeMap::new(),
            before,
            now: Seen::default(),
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

    /// The parts of a group or of a variable, if they were read.
    pub(super) fn parts(&self, reference: i64) -> Option<&[Variable]> {
        self.parts.get(&reference).map(Vec::as_slice)
    }

    pub(super) fn keep_parts(&mut self, reference: i64, variables: Vec<Variable>) {
        self.parts.insert(reference, variables);
    }

    /// Shows the variables of another call.
    pub(super) fn show_call(&mut self, view: FrameView) {
        self.keep_values();
        self.stop.view = view;
        self.keep_locals();
    }

    /// What was seen until now, for the next stop.
    pub(super) fn into_seen(mut self) -> Seen {
        self.keep_values();
        let mut seen = self.before;
        seen.update(self.now, self.stop.frames.len());
        seen
    }

    fn keep_values(&mut self) {
        let mut values = Values::new();
        for scope in &self.stop.view.scopes {
            let path = vec![scope.name.clone()];
            self.add_values(scope.variables_reference, &path, &mut values);
        }
        if let Some((depth, function)) = self.call() {
            let function = function.to_owned();
            self.now.keep(depth, &function, values);
        }
    }

    fn add_values(&self, reference: i64, path: &VariablePath, values: &mut Values) {
        for part in self.parts.get(&reference).into_iter().flatten() {
            let mut own = path.clone();
            own.push(part.name.clone());
            if part.variables_reference > 0 {
                self.add_values(part.variables_reference, &own, values);
            }
            values.entry(own).or_default().push(part.value.clone());
        }
    }

    /// How deep the current call is, and its function.
    fn call(&self) -> Option<(usize, &str)> {
        let depth = self.stop.frames.len() - self.stop.view.index;
        self.frame().map(|frame| (depth, frame.name.as_str()))
    }

    /// Whether the current call is the one that panicked.
    pub(super) fn panicked(&self) -> bool {
        let inner = self.stop.frames.first();
        inner.is_some_and(|frame| PANIC_CALLS.contains(&frame.name.as_str()))
            && self.stop.view.index == self.innermost
    }

    /// What the program did to get here.
    pub(super) fn verb(&self) -> &'static str {
        if self.panicked() {
            "Panicked"
        } else {
            "Stopped"
        }
    }

    /// Whether the current call has a local variable of this name.
    pub(super) fn has_local(&self, name: &str) -> bool {
        self.stop.view.locals.iter().any(|local| local.name == name)
    }

    /// Whether the variable at `path` changed since the last stop.
    pub(super) fn changed(&self, path: &VariablePath, value: &str) -> bool {
        self.call()
            .is_some_and(|call| self.before.differs(call, path, value))
    }

    /// Looks for the variable at `path` in the current call.
    pub(super) fn find(&self, path: &[String]) -> Found<'_> {
        let mut scopes = self.stop.view.scopes.iter();
        let scope = scopes.find(|scope| path.first() == Some(&scope.name));
        let Some(mut reference) = scope.map(|scope| scope.variables_reference) else {
            return Found::Missing;
        };
        let mut found = Found::Missing;
        for name in &path[1..] {
            if reference <= 0 {
                return Found::Missing;
            }
            let Some(parts) = self.parts.get(&reference) else {
                return Found::NotRead(reference);
            };
            // The last one hides the others of the same name.
            let Some(part) = parts.iter().rfind(|part| part.name == *name) else {
                return Found::Missing;
            };
            reference = part.variables_reference;
            found = Found::Variable(part);
        }
        found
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
