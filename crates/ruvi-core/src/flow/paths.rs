//! A flow whose map follows paths (decision 0093): each starts where
//! something happens, and its steps are in the order the code runs. A step
//! is one box and can hold several nodes, one for each place in the code.

use super::card::FlowSpan;
use super::session::FlowSession;
use super::types::{FlowNodeKind, FlowNodeState, FlowStyle};

/// The paths of a flow, in reading order. Every node but the first is in one
/// step, and the nodes are in the order of the steps.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FlowPaths {
    pub paths: Vec<FlowPath>,
    /// What is over the map, on the left and on the right.
    pub over: (FlowSpan, FlowSpan),
}

/// One path, or a group of steps with no order between them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FlowPath {
    /// Its title, which is also the group of its nodes. No two are the same.
    pub label: String,
    /// Whether it starts where something happens. The others are groups.
    pub is_start: bool,
    /// The style of its bar and of its count.
    pub style: FlowStyle,
    pub steps: Vec<FlowStep>,
    /// Where it goes on after the last step.
    pub end: Vec<FlowJoint>,
}

/// One box of a path.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FlowStep {
    pub title: String,
    /// What is at the end of the title's line, before Ruvi's mark.
    pub note: Vec<FlowSpan>,
    /// What the box says once it is selected.
    pub text: String,
    pub kind: FlowNodeKind,
    /// The ids of its nodes. It has at least one.
    pub nodes: Vec<String>,
    /// Whether it only tells something: none of its nodes gets an answer.
    pub only_tells: bool,
    /// Whether it is on a branch, beside the main way.
    pub is_side: bool,
    /// The lines between the box before and this one.
    pub before: Vec<FlowJoint>,
}

/// A line between two boxes of a path.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FlowJoint {
    pub mark: JointMark,
    pub text: String,
}

/// How a line between two boxes starts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum JointMark {
    /// No order between the two.
    #[default]
    None,
    /// On to the next box.
    Next,
    /// On to the next box, by a link that nobody could confirm.
    Unsure,
    /// Another way leaves here.
    Fork,
    /// Back to an earlier box.
    Back,
}

impl FlowPaths {
    /// The path and the step that node `id` is in.
    #[must_use]
    pub fn place_of(&self, id: &str) -> Option<(usize, usize)> {
        let steps = self.paths.iter().enumerate().flat_map(|(path, p)| {
            let steps = p.steps.iter().enumerate();
            steps.map(move |(step, s)| ((path, step), s))
        });
        let mut steps = steps.filter(|(_, step)| step.nodes.iter().any(|n| n == id));
        steps.next().map(|(place, _)| place)
    }

    /// How many steps come before step `step` of path `path`.
    #[must_use]
    pub fn steps_before(&self, (path, step): (usize, usize)) -> usize {
        let paths = self.paths.iter().take(path);
        paths.map(|p| p.steps.len()).sum::<usize>() + step
    }

    /// How many steps there are.
    #[must_use]
    pub fn len(&self) -> usize {
        self.steps_before((self.paths.len(), 0))
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl FlowSession {
    /// Shows Ruvi's own `nodes` along `paths`, as
    /// [`Self::set_host_nodes`]. Returns whether anything changed.
    pub fn set_host_paths(&mut self, nodes: Vec<FlowNodeState>, paths: Option<FlowPaths>) -> bool {
        let changed = self.set_host_nodes(nodes);
        if self.paths == paths {
            return changed;
        }
        self.paths = paths;
        self.bump_revision();
        true
    }
}
