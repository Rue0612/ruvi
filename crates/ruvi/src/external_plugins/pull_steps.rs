//! The steps of an explained pull request against its code (decision 0093).
//! The author's agent says what a step is and where it leads; Ruvi finds the
//! changes, puts what no step has in a group of its own, and looks up the
//! name of each link at both of its ends.

use std::collections::{BTreeMap, BTreeSet};

use ruvi_core::pull_request::PullRequestCode;
use ruvi_core::review::{DiffSide, HunkDecision, ReviewFile, ReviewSession};

use super::pull_explain::{Explanations, Path, Place};

/// Letters that tell the steps of a branch apart (`2a`).
const FIRST_LETTER: u8 = b'a';
const LAST_LETTER: u8 = b'z';
/// Most text of one step that names are looked up in. A step is a few
/// functions; a stranger's could be all of a large pull request.
const MAX_LOOKED_UP: usize = 512 * 1024;

/// An explained pull request, its steps found in its code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Explained {
    /// In reading order.
    pub(super) steps: Vec<Step>,
    pub(super) paths: Vec<PathOfSteps>,
    /// The files that have a change no step is about.
    pub(super) left: Vec<Left>,
    /// Places in the code that hold no change.
    pub(super) empty: usize,
    /// Names of steps that the text doesn't have.
    pub(super) lost: usize,
}

/// The steps `first..=last` of [`Explained::steps`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PathOfSteps {
    pub(super) title: String,
    pub(super) has_order: bool,
    pub(super) steps: std::ops::Range<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Step {
    /// `2`, or `2a` on a branch that leaves step 2.
    pub(super) number: String,
    pub(super) title: String,
    pub(super) text: String,
    /// At least one.
    pub(super) parts: Vec<Part>,
    pub(super) next: Vec<Link>,
    pub(super) is_side: bool,
}

/// The changes of one file that a step is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Part {
    pub(super) file: usize,
    pub(super) lines: Option<(DiffSide, usize, usize)>,
    hunks: Vec<usize>,
    /// Whether the file changed after the text was written. `None` when
    /// nobody can tell.
    pub(super) changed_since: Option<bool>,
}

/// A link to another step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Link {
    pub(super) to: usize,
    pub(super) name: String,
    pub(super) when: Option<String>,
    /// Whether the code of both steps has the name.
    pub(super) is_found: bool,
}

/// The changes of a file that no step is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Left {
    pub(super) file: usize,
    pub(super) hunks: Vec<usize>,
}

/// The answer to the changes `hunks` of `file`.
fn answer(file: &ReviewFile, hunks: &[usize]) -> HunkDecision {
    let decisions = hunks.iter().map(|hunk| file.hunks[*hunk].decision);
    let mut all = HunkDecision::Accepted;
    for decision in decisions {
        match decision {
            HunkDecision::Rejected => return decision,
            HunkDecision::Pending => all = decision,
            HunkDecision::Accepted => {}
        }
    }
    all
}

impl Part {
    pub(super) fn answer(&self, session: &ReviewSession) -> HunkDecision {
        answer(&session.files[self.file], &self.hunks)
    }
}

impl Left {
    pub(super) fn answer(&self, session: &ReviewSession) -> HunkDecision {
        answer(&session.files[self.file], &self.hunks)
    }
}

impl Step {
    pub(super) fn answer(&self, session: &ReviewSession) -> HunkDecision {
        let mut all = HunkDecision::Accepted;
        for part in &self.parts {
            match part.answer(session) {
                HunkDecision::Rejected => return HunkDecision::Rejected,
                HunkDecision::Pending => all = HunkDecision::Pending,
                HunkDecision::Accepted => {}
            }
        }
        all
    }
}

impl Explained {
    /// The answers so far: one for each step, and for each file left out.
    pub(super) fn answers(&self, session: &ReviewSession) -> Vec<HunkDecision> {
        let steps = self.steps.iter().map(|step| step.answer(session));
        steps
            .chain(self.left.iter().map(|left| left.answer(session)))
            .collect()
    }

    /// How many links have their name in the code, of how many.
    pub(super) fn found_links(&self) -> (usize, usize) {
        let links = self.steps.iter().flat_map(|step| &step.next);
        let found = links.clone().filter(|link| link.is_found).count();
        (found, links.count())
    }

    /// The path that step `step` is on.
    pub(super) fn path_of(&self, step: usize) -> usize {
        let mut paths = self.paths.iter();
        paths
            .position(|path| path.steps.contains(&step))
            .unwrap_or_default()
    }

    /// Finds `said` in the changes of `session`, which reads `code`. `None`
    /// when no step is about any of them.
    pub(super) fn new(
        said: &Explanations,
        session: &ReviewSession,
        code: &PullRequestCode,
    ) -> Option<Self> {
        let paths = code.files.iter().enumerate();
        let files: BTreeMap<&str, usize> = paths.map(|(at, file)| (&*file.path, at)).collect();
        let mut named = vec![BTreeSet::new(); session.files.len()];
        let mut whole = vec![false; session.files.len()];
        let mut empty = 0;
        let mut found: Vec<Vec<Part>> = Vec::with_capacity(said.steps.len());
        for step in &said.steps {
            let mut parts: Vec<Part> = Vec::new();
            for place in &step.places {
                let part = files.get(&*place.path);
                let part = part.and_then(|at| part_at(*at, place, session, code));
                match part {
                    Some(part) if parts.contains(&part) => {}
                    Some(part) => {
                        if part.lines.is_some() {
                            named[part.file].extend(part.hunks.iter().copied());
                        } else {
                            whole[part.file] = true;
                        }
                        parts.push(part);
                    }
                    None => empty += 1,
                }
            }
            found.push(parts);
        }
        // The one of a whole file is about what no other names.
        for part in found.iter_mut().flatten().filter(|p| p.lines.is_none()) {
            let rest = |hunk: &usize| !named[part.file].contains(hunk);
            if part.hunks.iter().any(rest) {
                part.hunks.retain(rest);
            }
        }
        let left = (0..session.files.len()).filter(|file| !whole[*file]);
        let left = left.filter_map(|file| {
            let hunks = 0..session.files[file].hunks.len();
            let hunks: Vec<_> = hunks.filter(|h| !named[file].contains(h)).collect();
            (!hunks.is_empty()).then_some(Left { file, hunks })
        });
        let left = left.collect();
        let looked_up = Lookup::new(&found, session, code);
        let (steps, paths) = in_order(said, found, &looked_up);
        (!steps.is_empty()).then_some(Self {
            steps,
            paths,
            left,
            empty,
            lost: said.lost,
        })
    }
}

fn part_at(
    file: usize,
    place: &Place,
    session: &ReviewSession,
    code: &PullRequestCode,
) -> Option<Part> {
    let reviewed = &session.files[file];
    let lines = place.lines.map(|(side, first, last)| {
        // A file that goes has only its old lines.
        let side = if reviewed.deletes() {
            DiffSide::Base
        } else {
            side
        };
        (side, first, last)
    });
    let hunks = match lines {
        Some((side, first, last)) => reviewed.hunks_on(side, first, last),
        None => (0..reviewed.hunks.len()).collect(),
    };
    let since = code.changed_since.as_ref();
    (!hunks.is_empty()).then(|| Part {
        file,
        lines,
        hunks,
        changed_since: since.map(|changed| changed.contains(&place.path)),
    })
}

/// The code of each step, to look names up in.
struct Lookup<'a>(Vec<Vec<&'a [String]>>);

impl<'a> Lookup<'a> {
    fn new(found: &[Vec<Part>], session: &'a ReviewSession, code: &PullRequestCode) -> Self {
        let texts = |parts: &Vec<Part>| {
            let mut left = MAX_LOOKED_UP;
            let parts = parts.iter().filter(|part| code.files[part.file].is_text);
            let texts = parts.map(|part| {
                let lines = code_of(part, &session.files[part.file]);
                let fits = lines.iter().take_while(|line| {
                    let rest = left.checked_sub(line.len() + 1);
                    left = rest.unwrap_or_default();
                    rest.is_some()
                });
                &lines[..fits.count()]
            });
            texts.collect()
        };
        Self(found.iter().map(texts).collect())
    }

    fn has(&self, step: usize, name: &str) -> bool {
        if is_trivial_link_name(name) {
            return false;
        }
        let mut lines = self.0[step].iter().copied().flatten();
        lines.any(|line| has_word(line, name))
    }
}

/// Common keywords, boilerplate tokens, and very short names that appear
/// across unrelated steps and cannot verify a link (decision 0165).
const TRIVIAL_LINK_NAMES: &[&str] = &[
    "fn", "let", "mut", "pub", "use", "mod", "for", "while", "loop", "match", "else", "return",
    "self", "Self", "true", "false", "const", "static", "struct", "enum", "impl", "trait", "type",
    "where", "async", "await", "move", "ref", "Some", "None", "Ok", "Err", "def", "class",
    "import", "from", "function", "var", "null", "void", "int", "str", "bool",
];

fn is_trivial_link_name(name: &str) -> bool {
    name.chars().count() < 3 || TRIVIAL_LINK_NAMES.contains(&name)
}

/// The lines that `part` is about: those it names, with the changes that
/// they touch, or all of the file.
fn code_of<'a>(part: &Part, file: &'a ReviewFile) -> &'a [String] {
    let is_old = file.deletes() || matches!(part.lines, Some((DiffSide::Base, ..)));
    let text = if is_old {
        &file.before_lines
    } else {
        &file.after_lines
    };
    let Some((_, mut first, mut last)) = part.lines else {
        return text;
    };
    for hunk in &part.hunks {
        let diff = file.hunks[*hunk].diff;
        let (start, count) = if is_old {
            (diff.old_start, diff.old_count)
        } else {
            (diff.new_start, diff.new_count)
        };
        first = first.min(start);
        last = last.max((start + count).saturating_sub(1));
    }
    let end = last.saturating_add(1).min(text.len());
    text.get(first..end).unwrap_or_default()
}

/// Whether `line` has `name`, and not as a part of a longer one.
fn has_word(line: &str, name: &str) -> bool {
    let is_part = |ch: char| ch.is_alphanumeric() || ch == '_';
    if !name.chars().any(is_part) {
        return false;
    }
    let joins = |inside: Option<char>, outside: Option<char>| {
        inside.is_some_and(is_part) && outside.is_some_and(is_part)
    };
    line.match_indices(name).any(|(at, _)| {
        let (before, after) = (&line[..at], &line[at + name.len()..]);
        !joins(name.chars().next(), before.chars().next_back())
            && !joins(name.chars().next_back(), after.chars().next())
    })
}

/// The steps that have a change, in reading order and with their numbers,
/// and the paths that still have a step.
fn in_order(
    said: &Explanations,
    mut found: Vec<Vec<Part>>,
    lookup: &Lookup<'_>,
) -> (Vec<Step>, Vec<PathOfSteps>) {
    let is_kept: Vec<bool> = found.iter().map(|parts| !parts.is_empty()).collect();
    let kept = |path: &Path| -> Vec<usize> {
        let steps = path.steps.iter().copied();
        steps.filter(|step| is_kept[*step]).collect()
    };
    let paths: Vec<(&Path, Vec<usize>)> = said.paths.iter().map(|p| (p, kept(p))).collect();
    let order = paths.iter().flat_map(|(_, steps)| steps);
    let new_place: BTreeMap<usize, usize> =
        order.enumerate().map(|(to, from)| (*from, to)).collect();
    let mut steps = Vec::new();
    let mut ways = Vec::new();
    let mut number = 0;
    let mut letter = FIRST_LETTER;
    for (path, old) in paths.iter().filter(|(_, steps)| !steps.is_empty()) {
        let sides = sides(said, old, path.has_order);
        let start = steps.len();
        for &at in old {
            let is_side = sides.contains(&at);
            let label = if is_side {
                let label = format!("{number}{}", char::from(letter));
                letter = (letter + 1).min(LAST_LETTER);
                label
            } else {
                number += 1;
                letter = FIRST_LETTER;
                number.to_string()
            };
            let step = &said.steps[at];
            let links = step.next.iter().filter_map(|link| {
                Some(Link {
                    to: *new_place.get(&link.to)?,
                    name: link.name.clone(),
                    when: link.when.clone(),
                    is_found: lookup.has(at, &link.name) && lookup.has(link.to, &link.name),
                })
            });
            steps.push(Step {
                number: label,
                title: step.title.clone(),
                text: step.text.clone(),
                parts: std::mem::take(&mut found[at]),
                next: links.collect(),
                is_side,
            });
        }
        ways.push(PathOfSteps {
            title: path.title.clone(),
            has_order: path.has_order,
            steps: start..steps.len(),
        });
    }
    (steps, ways)
}

/// The steps of the path `steps` that are on a branch: what a step of the
/// main way leads to beside its first link, and what only follows that.
fn sides(said: &Explanations, steps: &[usize], has_order: bool) -> BTreeSet<usize> {
    let mut sides = BTreeSet::new();
    let Some(&first) = steps.first().filter(|_| has_order) else {
        return sides;
    };
    let main_next = |step: usize| said.steps[step].next.first().map(|link| link.to);
    let mut main = first;
    let mut before = first;
    for &step in &steps[1..] {
        let leaves = said.steps[main].next.iter().skip(1);
        let mut leaves = leaves.map(|link| link.to);
        let follows_side = sides.contains(&before) && main_next(before) == Some(step);
        if main_next(main) != Some(step) && (leaves.any(|to| to == step) || follows_side) {
            sides.insert(step);
        } else {
            main = step;
        }
        before = step;
    }
    sides
}

#[cfg(test)]
#[path = "pull_steps_tests.rs"]
mod tests;
