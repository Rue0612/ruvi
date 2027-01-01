//! The steps that a `tree` map can be told as (`paths` of `ui/flow/open`).

use serde::{Deserialize, Serialize};

/// "When" something happens, "Then" these steps, in the order they happen.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FlowPath {
    /// What happens, which completes "When …": `You search`. At most 40
    /// characters, and no two the same.
    pub title: String,
    /// A group of steps with no order between them, such as tests.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub group: bool,
    /// Its steps, at most 64 in all the paths.
    pub steps: Vec<FlowPathStep>,
}

/// One step: a short sentence about what happens, and the nodes that do it.
/// Selected, it shows their bodies, and their warnings are on its row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FlowPathStep {
    /// A short, full sentence.
    pub title: String,
    /// When it is taken, for a step beside the main way: it completes
    /// "If …".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when: Option<String>,
    /// The ids of its nodes. A node belongs to the first step that names it.
    pub nodes: Vec<String>,
}
