//! The parts of the DAP schema that Ruvi uses. Unknown fields are ignored.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// The body of the event with what the adapter can do, of what Ruvi asks for.
#[derive(Debug, Default, Deserialize)]
pub(super) struct NewCapabilities {
    capabilities: Capabilities,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Capabilities {
    exception_breakpoint_filters: Vec<ExceptionFilter>,
}

#[derive(Debug, Deserialize)]
struct ExceptionFilter {
    filter: String,
}

impl NewCapabilities {
    /// One that isn't understood has nothing that Ruvi needs.
    pub(super) fn read(body: &serde_json::Value) -> Self {
        Self::deserialize(body).unwrap_or_default()
    }

    /// Whether it can stop on errors of the kind `filter`.
    pub(super) fn stops_on(&self, filter: &str) -> bool {
        let mut known = self.capabilities.exception_breakpoint_filters.iter();
        known.any(|known| known.filter == filter)
    }
}

/// The program to debug and where.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Launch {
    /// The project's folder. The user must have trusted it.
    pub root: PathBuf,
    /// Executable to debug.
    pub program: PathBuf,
    /// Its arguments.
    pub args: Vec<String>,
    /// Environment variables added to Ruvi's own.
    pub env: BTreeMap<String, String>,
    /// The folder it runs in.
    pub cwd: PathBuf,
}

/// A breakpoint on a line, as the user set it.
///
/// `condition`, `hit_condition` and `log_message` can run any code: the
/// adapter evaluates them. They must come from the user, never from a file of
/// the project.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceBreakpoint {
    /// Line, from 1.
    pub line: u32,
    /// Stops only when this expression is true.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub condition: Option<String>,
    /// Stops only after this many hits (`5`, `>= 5`, `% 5`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hit_condition: Option<String>,
    /// Makes it a logpoint: prints this and goes on. `{expression}` prints
    /// a value.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub log_message: Option<String>,
}

/// What the adapter made of a [`SourceBreakpoint`].
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Breakpoint {
    /// Names it in `breakpoint` and `stopped` events.
    #[serde(default)]
    pub id: Option<i64>,
    /// Whether the program can stop there.
    pub verified: bool,
    /// Why it can't, or other details.
    #[serde(default)]
    pub message: Option<String>,
    /// The line it really is on.
    #[serde(default)]
    pub line: Option<u32>,
}

/// A thread of the program.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Thread {
    /// Used by the step requests.
    pub id: i64,
    /// Name to show.
    pub name: String,
}

/// Where the source of a frame is.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Source {
    /// Short name.
    #[serde(default)]
    pub name: Option<String>,
    /// File, when there is one on disk.
    #[serde(default)]
    pub path: Option<PathBuf>,
}

/// One call on a stopped thread's stack.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct StackFrame {
    /// Valid until the program goes on.
    pub id: i64,
    /// Function name.
    pub name: String,
    /// `None` for code without source.
    #[serde(default)]
    pub source: Option<Source>,
    /// Line, from 1; 0 without a source.
    pub line: u32,
    /// Column, from 1; 0 without a source.
    pub column: u32,
}

/// A group of variables of a frame (`Local`, `Static`, ...).
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Scope {
    /// Name to show.
    pub name: String,
    /// Asks for its variables.
    pub variables_reference: i64,
    /// Whether reading it is slow, so it should wait for the user.
    #[serde(default)]
    pub expensive: bool,
}

/// A value of the program.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Variable {
    /// Name to show.
    pub name: String,
    /// Value as text.
    pub value: String,
    /// Type name.
    #[serde(default, rename = "type")]
    pub kind: Option<String>,
    /// Asks for its parts; 0 when it has none.
    #[serde(default)]
    pub variables_reference: i64,
}

/// The result of an expression.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Evaluated {
    /// Value as text.
    pub result: String,
    /// Type name.
    #[serde(default, rename = "type")]
    pub kind: Option<String>,
    /// Asks for its parts; 0 when it has none.
    #[serde(default)]
    pub variables_reference: i64,
}
