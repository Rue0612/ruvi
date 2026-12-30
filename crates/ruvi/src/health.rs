//! `:checkhealth`: what doesn't work and how to fix it, then what does.
//!
//! It only looks: it starts no program, uses no network and reads no file of
//! the project.

mod checks;

use ruvi_core::coords::BufferRow;
use ruvi_core::highlight::HighlightGroup;
use ruvi_core::view_look::ViewLook;

pub(crate) use self::checks::{Facts, check};

const GOOD_MARK: &str = "✓ ";
const WARNING_MARK: &str = "▲ ";
const ERROR_MARK: &str = "✗ ";
/// Before a line that belongs to the one above, as wide as a mark.
const INDENT: &str = "  ";
/// Columns between a name and what is said about it.
const GAP: usize = 3;
/// Most names in the line of a part; the others are inside its fold.
const MAX_NAMES: usize = 6;

/// The color of what is less important, as that of brackets.
const MUTED: Option<HighlightGroup> = Some(HighlightGroup::Punctuation);

/// How bad a [`Problem`] is, the worst first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Severity {
    /// Something that was turned on doesn't work.
    Error,
    /// Something is missing or less than it could be.
    Warning,
}

/// Something to fix.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Problem {
    severity: Severity,
    title: String,
    /// What the user goes without.
    effect: String,
    /// What to do, and the command that does it.
    fix: (&'static str, String),
}

/// Something that works.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Good {
    name: String,
    detail: String,
}

/// One part of Ruvi, such as its plugins.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Part {
    name: &'static str,
    good: Vec<Good>,
    problems: Vec<Problem>,
}

impl Part {
    fn new(name: &'static str) -> Self {
        Self {
            name,
            ..Self::default()
        }
    }

    fn good(&mut self, name: impl Into<String>, detail: impl AsRef<str>) {
        self.good.push(Good {
            name: name.into(),
            detail: one_line(detail.as_ref()),
        });
    }

    fn problem(
        &mut self,
        severity: Severity,
        title: impl AsRef<str>,
        effect: impl Into<String>,
        fix: (&'static str, impl Into<String>),
    ) {
        self.problems.push(Problem {
            severity,
            title: one_line(title.as_ref()),
            effect: effect.into(),
            fix: (fix.0, fix.1.into()),
        });
    }

    /// The names of what works, the last ones as a count.
    fn names(&self) -> String {
        let names: Vec<_> = self.good.iter().map(|good| good.name.as_str()).collect();
        let (shown, rest) = names.split_at(names.len().min(MAX_NAMES));
        let mut text = shown.join(", ");
        if !rest.is_empty() {
            text = format!("{text} and {} more", rest.len());
        }
        text
    }
}

/// `text` in one line: what a program said can have several.
fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The text of the view while it is written, with its colors and folds.
#[derive(Default)]
struct Page {
    text: String,
    row: usize,
    look: ViewLook,
}

impl Page {
    /// Writes a line of `(text, color)` pieces.
    fn line(&mut self, pieces: &[(&str, Option<HighlightGroup>)]) {
        let mut spans = Vec::new();
        let mut col = 0;
        for &(piece, group) in pieces {
            let end = col + piece.len();
            spans.extend(group.map(|group| (col, end, group)));
            self.text.push_str(piece);
            col = end;
        }
        if !spans.is_empty() {
            self.look.highlights.insert(BufferRow(self.row), spans);
        }
        self.text.push('\n');
        self.row += 1;
    }

    fn problem(&mut self, problem: &Problem) {
        let (mark, color) = match problem.severity {
            Severity::Error => (ERROR_MARK, HighlightGroup::TagError),
            Severity::Warning => (WARNING_MARK, HighlightGroup::Type),
        };
        self.line(&[(mark, Some(color)), (&problem.title, None)]);
        self.line(&[(INDENT, None), (&problem.effect, MUTED)]);
        let (label, command) = &problem.fix;
        let command = (command.as_str(), Some(HighlightGroup::Raw));
        self.line(&[(INDENT, None), (label, MUTED), (": ", MUTED), command]);
        self.line(&[]);
    }

    /// Writes what works in `part` as a fold: its names, then a line for each.
    fn good(&mut self, part: &Part, width: usize) {
        let first = self.row;
        let name = format!("{:width$}", part.name);
        let mark = (GOOD_MARK, Some(HighlightGroup::String));
        self.line(&[mark, (&name, None), (&part.names(), MUTED)]);
        for good in &part.good {
            let name = format!("{:width$}", good.name);
            self.line(&[(INDENT, None), (&name, None), (&good.detail, MUTED)]);
        }
        self.look.folds.push((first, self.row - 1));
    }
}

/// `1 error`, `2 errors`.
fn count(number: usize, what: &str) -> String {
    let plural = if number == 1 { "" } else { "s" };
    format!("{number} {what}{plural}")
}

/// How many problems there are, in words.
fn summary(problems: &[&Problem]) -> String {
    let of = |severity| problems.iter().filter(|p| p.severity == severity).count();
    let counts = [
        (of(Severity::Error), "error"),
        (of(Severity::Warning), "warning"),
    ];
    let said: Vec<_> = counts
        .into_iter()
        .filter(|&(number, _)| number > 0)
        .map(|(number, what)| count(number, what))
        .collect();
    if said.is_empty() {
        "No problems found".to_owned()
    } else {
        said.join(", ")
    }
}

/// The text of the view: the problems, the worst first, then what works.
pub(crate) fn page(parts: &[Part]) -> (String, ViewLook) {
    let mut problems: Vec<_> = parts.iter().flat_map(|part| &part.problems).collect();
    problems.sort_by_key(|problem| problem.severity);
    let mut page = Page::default();
    page.line(&[(&summary(&problems), None)]);
    page.line(&[]);
    for problem in problems {
        page.problem(problem);
    }
    let good: Vec<_> = parts.iter().filter(|part| !part.good.is_empty()).collect();
    if !good.is_empty() {
        page.line(&[("All good", Some(HighlightGroup::Heading))]);
    }
    let names = good
        .iter()
        .flat_map(|part| part.good.iter().map(|good| good.name.as_str()))
        .chain(good.iter().map(|part| part.name));
    let longest = names.map(|name| name.chars().count()).max();
    for part in good {
        page.good(part, longest.unwrap_or(0) + GAP);
    }
    (page.text, page.look)
}

#[cfg(test)]
mod tests;
