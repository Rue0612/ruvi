//! The lines between the steps of an explained pull request (decision 0093):
//! how one leads to the next, where a path splits, and where others join.

use ruvi_core::flow::map::text_width;
use ruvi_core::flow::{FlowJoint, JointMark};

use super::pull_paths::{LINE_COLS, Map, start_in};
use super::pull_steps::{Link, PathOfSteps};

pub(super) const NOT_FOUND: &str = "Ruvi didn't find this link in the code";

impl Map<'_> {
    /// The last step of the main way of `path`.
    fn last_of(&self, path: &PathOfSteps) -> Option<usize> {
        let mut steps = path.steps.clone().rev();
        steps.find(|step| !self.explained.steps[*step].is_side)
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
        let Some(link) = step.next.first() else {
            return lines;
        };
        let to = &self.explained.steps[link.to];
        let (mark, text) = if !path.steps.contains(&link.to) {
            (JointMark::Next, format!("▸ Goes on with “{}”", to.title))
        } else if link.to <= last {
            (JointMark::Back, format!("Goes back to step {}", to.number))
        } else {
            return lines;
        };
        lines.extend(unsure(link));
        lines.push(line(mark, &text));
        lines
    }

    /// The ways that leave step `at` beside the main one and have no box
    /// after it.
    fn other_ways(&self, at: usize, path: &PathOfSteps) -> Vec<FlowJoint> {
        let steps = &self.explained.steps;
        let links = steps[at].next.iter().skip(1);
        let links = links.filter(|link| !(path.steps.contains(&link.to) && steps[link.to].is_side));
        let ways = links.map(|link| {
            let goes = format!("goes on at step {}", steps[link.to].number);
            let words = match condition(link) {
                Some(when) => {
                    // What it does comes whole: a long condition is cut.
                    let room = LINE_COLS - text_width(&goes) - text_width(", it ");
                    format!("{}, it {goes}", in_cols(&when, room))
                }
                None => format!("It also {goes}"),
            };
            unsure(link)
                .into_iter()
                .chain([line(JointMark::Fork, &words)])
        });
        ways.flatten().collect()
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
            let leaves = main.and_then(link).map(|link| {
                let words = condition(link).unwrap_or_else(|| "Also".to_owned());
                (link, words)
            });
            // One that follows on the same branch has its own line.
            let follows = at.checked_sub(1).and_then(link);
            let follows = follows.map(|link| (link, "Then".to_owned()));
            let Some((link, words)) = leaves.or(follows) else {
                return Vec::new();
            };
            let way = line(JointMark::Fork, &words);
            return unsure(link).into_iter().chain([way]).collect();
        }
        let mut lines = Vec::new();
        if let Some(main) = main.filter(|main| main + 1 == at) {
            lines.extend(self.other_ways(main, path));
        }
        let joins = self.joins(at, path);
        let Some(main) = main else {
            lines.extend(joins.map(|joins| line(JointMark::None, &joins)));
            return lines;
        };
        let missing = link(main).and_then(unsure);
        match joins {
            None if missing.is_some() => lines.extend(missing),
            joins => {
                lines.extend(missing);
                lines.push(line(JointMark::Next, &joins.unwrap_or_default()));
            }
        }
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
        let first = &self.labels[*others.first()?];
        let more = match others.len() {
            1 => String::new(),
            n => format!(" (and {} more)", n - 1),
        };
        let words = "◂ Also happens when “";
        let room = LINE_COLS - text_width(words) - text_width(&more) - 1;
        Some(format!("{words}{}”{more}", in_cols(first, room)))
    }
}

fn in_cols(text: &str, cols: usize) -> String {
    if text_width(text) > cols {
        start_in(text, cols - 1)
    } else {
        text.to_owned()
    }
}

fn line(mark: JointMark, text: &str) -> FlowJoint {
    FlowJoint {
        mark,
        text: in_cols(text, LINE_COLS),
    }
}

/// What Ruvi says about a link that is not in the code of both its steps. It
/// has a line of its own, so that nothing cuts it.
fn unsure(link: &Link) -> Option<FlowJoint> {
    (!link.is_found).then(|| line(JointMark::Unsure, NOT_FOUND))
}

/// When a way beside the main one is taken.
fn condition(link: &Link) -> Option<String> {
    let when = link.when.as_deref()?;
    Some(format!("If {when}"))
}
