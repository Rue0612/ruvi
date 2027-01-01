//! The steps that a plugin tells for a map (decision 0160): "When" something
//! happens, "Then" these steps, each about some of its nodes. Ruvi shows them
//! only as another look at the same nodes, and what no step has always shows
//! in a group of Ruvi's own.

use std::collections::BTreeSet;

use super::card::FlowSpan;
use super::error::FlowError;
use super::mark::FlowMark;
use super::paths::{FlowJoint, FlowPath, FlowPaths, FlowStep, JointMark};
use super::session::FlowSession;
use super::types::{
    FlowNodeKind, FlowNodeState, FlowStyle, FlowTarget, MAX_GROUP_CHARS, MAX_NODE_TITLE_CHARS,
};
use super::validate::{sanitize_checked_single, sanitize_single_line};

/// Most paths of a flow, and steps in all of them.
pub const MAX_PATHS: usize = 16;
pub const MAX_STEPS: usize = 64;

/// Group of the changes that no step is about. Only Ruvi makes it.
const LEFT: &str = "Not explained";
/// Group of the other nodes that no step is about.
const BESIDE: &str = "Also on this map";
/// What parts the texts of a card's line.
const PARTS: char = '·';
/// Over a review, which changes nothing by itself.
const UNTIL: &str = "Nothing changes in your files until you finish";

/// A path as its plugin tells it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ToldPath {
    /// What happens: it completes "When …".
    pub title: String,
    /// Whether it is a group of changes with no order, and not a start.
    pub is_group: bool,
    pub steps: Vec<ToldStep>,
}

/// One step of a [`ToldPath`]. Its text and its warnings are those of its
/// nodes, as they are now.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ToldStep {
    pub title: String,
    /// When it is taken, for one that is beside the main way.
    pub when: Option<String>,
    /// The ids of its nodes.
    pub nodes: Vec<String>,
}

/// Which look of a map shows, when its plugin told steps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FlowLook {
    /// Not chosen yet: the groups show until it is.
    #[default]
    Unset,
    Steps,
    Groups,
}

pub(super) fn validate_paths(raw: Vec<ToldPath>) -> Result<Vec<ToldPath>, FlowError> {
    if raw.len() > MAX_PATHS {
        return Err(FlowError::TooMuchText("paths"));
    }
    if raw.iter().map(|path| path.steps.len()).sum::<usize>() > MAX_STEPS {
        return Err(FlowError::TooMuchText("paths.steps"));
    }
    let mut titles = BTreeSet::from([LEFT.to_owned(), BESIDE.to_owned()]);
    let path = |path: ToldPath| {
        let title = sanitize_checked_single(path.title.trim(), "path.title", MAX_GROUP_CHARS)?;
        if title.is_empty() || !titles.insert(title.clone()) {
            return Err(FlowError::InvalidId(title));
        }
        let steps = path.steps.into_iter().map(validate_step);
        Ok(ToldPath {
            title,
            is_group: path.is_group,
            steps: steps.collect::<Result<_, _>>()?,
        })
    };
    raw.into_iter().map(path).collect()
}

fn validate_step(raw: ToldStep) -> Result<ToldStep, FlowError> {
    let when = raw
        .when
        .map(|when| sanitize_checked_single(&when, "step.when", MAX_GROUP_CHARS));
    Ok(ToldStep {
        title: sanitize_checked_single(&raw.title, "step.title", MAX_NODE_TITLE_CHARS)?,
        when: when.transpose()?.filter(|when| !when.is_empty()),
        nodes: raw
            .nodes
            .iter()
            .map(|id| sanitize_single_line(id))
            .collect(),
    })
}

/// The line over a step.
fn joint(mark: JointMark, text: String) -> Vec<FlowJoint> {
    vec![FlowJoint { mark, text }]
}

/// The steps of the nodes at `nodes`, one each, for a group of Ruvi's own.
fn own_group<'a>(
    label: &str,
    style: FlowStyle,
    nodes: impl Iterator<Item = &'a FlowNodeState>,
) -> Option<FlowPath> {
    let steps = nodes.enumerate().map(|(at, node)| FlowStep {
        title: node.title.clone(),
        note: warnings(&[node]),
        text: node.body.clone(),
        kind: node.kind,
        only_tells: !is_change(node),
        nodes: vec![node.id.clone()],
        before: (at > 0).then(FlowJoint::default).into_iter().collect(),
        ..FlowStep::default()
    });
    let steps: Vec<_> = steps.collect();
    (!steps.is_empty()).then(|| FlowPath {
        label: label.to_owned(),
        style,
        steps,
        ..FlowPath::default()
    })
}

/// Whether `node` is about a change of a review, which gets an answer.
const fn is_change(node: &FlowNodeState) -> bool {
    matches!(node.target, FlowTarget::Review { .. })
}

/// What the cards of `nodes` warn of, each once.
fn warnings(nodes: &[&FlowNodeState]) -> Vec<FlowSpan> {
    let cards = nodes.iter().filter_map(|node| node.card.as_ref());
    let spans = cards.flat_map(|card| card.lines.iter().flatten());
    let mut found: Vec<FlowSpan> = Vec::new();
    for span in spans.filter(|span| matches!(span.style, FlowStyle::Warn | FlowStyle::Risk)) {
        let text = span
            .text
            .trim_matches(|c: char| c == PARTS || c.is_whitespace());
        if text.is_empty() || found.iter().any(|other| other.text.ends_with(text)) {
            continue;
        }
        let gap = if found.is_empty() { "" } else { " · " };
        found.push(FlowSpan {
            text: format!("{gap}{text}"),
            style: span.style,
            ..FlowSpan::default()
        });
    }
    found
}

/// What the plugin says of `nodes`, under the title of each when there are
/// several.
fn words(nodes: &[&FlowNodeState]) -> String {
    if let [node] = nodes {
        return node.body.clone();
    }
    let words = nodes.iter();
    let words: Vec<_> = words
        .map(|node| format!("{}\n{}", node.title, node.body))
        .collect();
    words.join("\n\n")
}

impl FlowSession {
    /// Whether its plugin told steps.
    #[must_use]
    pub const fn has_told(&self) -> bool {
        !self.told.is_empty()
    }

    /// Shows the steps its plugin told, or its groups, as [`Self::look`]
    /// says. Without a look yet, its paths are not from a plugin: they stay.
    /// Returns whether anything changed.
    pub fn lay_told(&mut self) -> bool {
        if self.look == FlowLook::Unset {
            return false;
        }
        let shows = self.has_told() && self.look == FlowLook::Steps;
        let paths = shows.then(|| self.told_paths());
        if self.paths == paths {
            return false;
        }
        self.paths = paths;
        self.bump_revision();
        true
    }

    /// The ids of the nodes in the order that the map tells them: the first,
    /// which is about all of it, then those of each step.
    #[must_use]
    pub fn lesson(&self) -> Vec<&str> {
        let first = self.nodes.iter().take(1).map(|node| node.id.as_str());
        match &self.paths {
            Some(paths) => {
                let steps = paths.paths.iter().flat_map(|path| &path.steps);
                let nodes = steps.flat_map(|step| step.nodes.iter().map(String::as_str));
                first.chain(nodes).collect()
            }
            None => self.nodes.iter().map(|node| node.id.as_str()).collect(),
        }
    }

    /// The group that the map shows node `id` in: its path's, or its own.
    #[must_use]
    pub fn group_of(&self, id: &str) -> Option<&str> {
        if let Some(paths) = &self.paths {
            let (path, _) = paths.place_of(id)?;
            return Some(&paths.paths[path].label);
        }
        let node = self.nodes.iter().find(|node| node.id == id);
        node?.group.as_deref()
    }

    fn told_paths(&self) -> FlowPaths {
        // The first node is about all of it: it is in no step.
        let mut left: Vec<&FlowNodeState> = self.nodes.iter().skip(1).collect();
        let mut main = 0;
        let mut paths: Vec<FlowPath> = Vec::new();
        for path in &self.told {
            let steps = Self::told_steps(path, &mut left, &mut main);
            if !steps.is_empty() {
                paths.push(FlowPath {
                    label: path.title.clone(),
                    is_start: !path.is_group,
                    steps,
                    ..FlowPath::default()
                });
            }
        }
        let changes = left.iter().filter(|node| is_change(node)).copied();
        paths.extend(own_group(LEFT, FlowStyle::Warn, changes));
        // Such as what was checked: under the plugin's own names.
        let taken: BTreeSet<String> = paths.iter().map(|path| path.label.clone()).collect();
        let mut beside: Vec<(&str, Vec<&FlowNodeState>)> = Vec::new();
        for node in left.iter().filter(|node| !is_change(node)) {
            let label = node.group.as_deref();
            let label = label.filter(|label| !taken.contains(*label) && *label != LEFT);
            let label = label.unwrap_or(BESIDE);
            match beside.iter_mut().find(|(other, _)| *other == label) {
                Some((_, nodes)) => nodes.push(node),
                None => beside.push((label, vec![node])),
            }
        }
        for (label, nodes) in beside {
            paths.extend(own_group(label, FlowStyle::Default, nodes.into_iter()));
        }
        let over = |text, style| FlowSpan {
            text,
            style,
            ..FlowSpan::default()
        };
        FlowPaths {
            paths,
            over: (
                over(UNTIL.to_owned(), FlowStyle::Muted),
                over(self.runs(), FlowStyle::Warn),
            ),
        }
    }

    /// How many of the files that wait for an answer can run once accepted,
    /// by Ruvi's own marks.
    fn runs(&self) -> String {
        let marked =
            (self.nodes.iter()).filter(|node| self.marks.get(&node.id) == Some(&FlowMark::CanRun));
        let files: BTreeSet<_> = marked
            .filter_map(|node| match &node.target {
                FlowTarget::Review { file, .. } => file.as_ref(),
                _ => None,
            })
            .collect();
        match files.len() {
            0 => String::new(),
            1 => "1 file can run on its own".to_owned(),
            count => format!("{count} files can run on their own"),
        }
    }

    /// The boxes of `path`. Takes their nodes from `left`, so that each is in
    /// one step, and numbers go on from `main`.
    fn told_steps(
        path: &ToldPath,
        left: &mut Vec<&FlowNodeState>,
        main: &mut usize,
    ) -> Vec<FlowStep> {
        let mut steps: Vec<FlowStep> = Vec::new();
        let mut side = 0;
        for told in &path.steps {
            let (mine, rest): (Vec<_>, Vec<_>) = std::mem::take(left)
                .into_iter()
                .partition(|node| told.nodes.contains(&node.id));
            *left = rest;
            if mine.is_empty() {
                continue;
            }
            // The first one of a path leaves from nowhere.
            let when = told.when.as_ref().filter(|_| !steps.is_empty());
            let asks = mine.iter().any(|node| is_change(node));
            let number = if !asks {
                // What only tells something is no part of the story.
                String::new()
            } else if when.is_some() {
                side += 1;
                format!("{main}{}", letter(side))
            } else {
                side = 0;
                *main += 1;
                main.to_string()
            };
            let before = match when {
                Some(when) => joint(JointMark::Fork, format!("If {when}")),
                None if steps.is_empty() => Vec::new(),
                None if path.is_group => joint(JointMark::None, String::new()),
                None => joint(JointMark::Next, String::new()),
            };
            let risky = mine.iter().any(|node| node.kind == FlowNodeKind::Risk);
            // As the step tells them, and not as the map has them.
            let order = told
                .nodes
                .iter()
                .filter(|id| mine.iter().any(|n| n.id == **id));
            let mut seen = BTreeSet::new();
            steps.push(FlowStep {
                title: format!("{number:<2} {}", told.title).trim().to_owned(),
                note: warnings(&mine),
                text: words(&mine),
                kind: if risky {
                    FlowNodeKind::Risk
                } else {
                    FlowNodeKind::Explain
                },
                nodes: order.filter(|id| seen.insert(*id)).cloned().collect(),
                only_tells: !asks,
                is_side: when.is_some(),
                before,
            });
        }
        steps
    }
}

/// The letter of the branch `at` of a step, from 1.
fn letter(at: usize) -> char {
    u8::try_from(at - 1).map_or('z', |at| char::from((b'a' + at).min(b'z')))
}

#[cfg(test)]
#[path = "told_paths_tests.rs"]
mod tests;
