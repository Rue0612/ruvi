//! The lines between the steps of an explained pull request (decision 0093):
//! how one leads to the next, where a path splits, and where others join.

use ruvi_core::flow::map::text_width;
use ruvi_core::flow::{FlowJoint, JointMark};

use super::pull_paths::{Map, NOTE_COLS, inside, name, start_in, way};
use super::pull_steps::{Link, PathOfSteps};

pub(super) const NOT_FOUND: &str = "not found in the code";

impl Map<'_> {
    /// The last step of the main way of `path`.
    fn last_of(&self, path: &PathOfSteps) -> Option<usize> {
        let mut steps = path.steps.clone().rev();
        steps.find(|step| !self.explained.steps[*step].is_side)
    }

    /// The step of another path that `path` goes on to.
    pub(super) fn goes_to(&self, path: &PathOfSteps) -> Option<usize> {
        let last = &self.explained.steps[self.last_of(path)?];
        let to = last.next.first()?.to;
        (!path.steps.contains(&to)).then_some(to)
    }

    /// The lines after the last step: where the main way goes on.
    pub(super) fn end(&self, path: &PathOfSteps) -> Vec<FlowJoint> {
        let Some(last) = self.last_of(path).filter(|_| path.has_order) else {
            return Vec::new();
        };
        let mut lines = Vec::new();
        if last + 1 == path.steps.end {
            lines.extend(self.other_ways(last, path));
        }
        let step = &self.explained.steps[last];
        lines.extend(step.next.first().and_then(|link| {
            let to = &self.explained.steps[link.to];
            let (mark, text) = if !path.steps.contains(&link.to) {
                (JointMark::Next, format!("then {}", name(to)))
            } else if link.to <= last {
                (JointMark::Back, format!("back to {}", to.number))
            } else {
                return None;
            };
            Some(if link.is_found {
                FlowJoint { mark, text }
            } else {
                unsure(&text)
            })
        }));
        lines
    }

    /// The ways that leave step `at` beside the main one and have no box
    /// after it.
    fn other_ways(&self, at: usize, path: &PathOfSteps) -> Vec<FlowJoint> {
        let steps = &self.explained.steps;
        let links = steps[at].next.iter().skip(1);
        let links = links.filter(|link| !(path.steps.contains(&link.to) && steps[link.to].is_side));
        let line = |link: &Link| FlowJoint {
            mark: JointMark::Fork,
            text: format!("to {} {}", steps[link.to].number, condition(link)),
        };
        links.map(line).collect()
    }

    /// The lines over step `at` of `path`.
    pub(super) fn before(&self, at: usize, path: &PathOfSteps) -> Vec<FlowJoint> {
        let steps = &self.explained.steps;
        if !path.has_order {
            let gap = (at > path.steps.start).then(FlowJoint::default);
            return gap.into_iter().collect();
        }
        let main = (path.steps.start..at)
            .rev()
            .find(|step| !steps[*step].is_side);
        let link = |from: usize| steps[from].next.iter().find(|link| link.to == at);
        if steps[at].is_side {
            let leaves = main.and_then(link).map(|link| FlowJoint {
                mark: JointMark::Fork,
                text: if link.is_found {
                    condition(link)
                } else {
                    format!("{}, {NOT_FOUND}", condition(link))
                },
            });
            // One that follows on the same branch has its own line.
            let follows = at.checked_sub(1).and_then(link).map(|link| FlowJoint {
                mark: JointMark::Fork,
                text: format!("then {}", way(link)),
            });
            return leaves.or(follows).into_iter().collect();
        }
        let mut lines = Vec::new();
        if let Some(main) = main.filter(|main| main + 1 == at) {
            lines.extend(self.other_ways(main, path));
        }
        let joins = self.joins(at, path);
        lines.extend(match (main.map(link), joins) {
            (None, None) => None,
            (None, Some(joins)) => Some(FlowJoint {
                mark: JointMark::None,
                text: joins,
            }),
            (Some(Some(link)), None) if !link.is_found => Some(unsure(&way(link))),
            (Some(Some(link)), Some(joins)) if !link.is_found => Some(unsure(&joins)),
            (Some(link), joins) => Some(FlowJoint {
                mark: JointMark::Next,
                text: joins.or_else(|| link.map(way)).unwrap_or_default(),
            }),
        });
        lines
    }

    /// The other paths that come to step `at` of `path`, in words.
    fn joins(&self, at: usize, path: &PathOfSteps) -> Option<String> {
        let explained = self.explained;
        let own = explained.path_of(path.steps.start);
        let paths = explained.paths.iter().enumerate();
        let others = paths.filter(|(index, other)| {
            let mut steps = explained.steps[other.steps.clone()].iter();
            *index != own
                && other.has_order
                && steps.any(|step| step.next.iter().any(|link| link.to == at))
        });
        let others: Vec<usize> = others.map(|(index, _)| index).collect();
        let first = inside(&self.labels[*others.first()?]);
        Some(match others.len() {
            1 => format!("also when {first}"),
            more => format!("also when {first} (+{})", more - 1),
        })
    }
}

/// `line` in the width of the boxes. What Ruvi found is never cut: it goes
/// on a line of its own.
pub(super) fn in_room(line: FlowJoint) -> Vec<FlowJoint> {
    if text_width(&line.text) <= NOTE_COLS {
        return vec![line];
    }
    let found = line.text.strip_suffix(NOT_FOUND);
    let text = found.map_or(&*line.text, |text| text.trim_end_matches(", "));
    let text = if text_width(text) > NOTE_COLS {
        start_in(text, NOTE_COLS - 1)
    } else {
        text.to_owned()
    };
    let more = found.map(|_| FlowJoint {
        mark: JointMark::None,
        text: NOT_FOUND.to_owned(),
    });
    let first = FlowJoint { text, ..line };
    std::iter::once(first).chain(more).collect()
}

fn unsure(text: &str) -> FlowJoint {
    let text = if text.is_empty() {
        NOT_FOUND.to_owned()
    } else {
        format!("{text}, {NOT_FOUND}")
    };
    FlowJoint {
        mark: JointMark::Unsure,
        text,
    }
}

/// When a way beside the main one is taken.
fn condition(link: &Link) -> String {
    match &link.when {
        Some(when) => format!("if {when}"),
        None => format!("also {}", way(link)),
    }
}
