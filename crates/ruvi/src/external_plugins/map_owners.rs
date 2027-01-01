//! Which changes of a review each node of its map asks about (decision
//! 0061). A node with lines, or a hunk, owns the hunks it touches; the first
//! node of a whole file owns what is left there. What no node of the plugin
//! owns gets a node of Ruvi's own, so no change can go unasked.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use ruvi_core::flow::{
    FlowCardState, FlowLines, FlowMark, FlowNodeKind, FlowNodeState, FlowSession, FlowSpan,
    FlowStyle, FlowTarget, HOST_NODE_PREFIX, MAX_NODE_TITLE_CHARS,
};
use ruvi_core::review::{HunkDecision, ReviewFile, ReviewSession};

use super::map_marks::own_rows;

/// Group of the nodes Ruvi adds.
const REST_GROUP: &str = "Not on the map";
/// What such a node says of its file's changes.
const REST_BODY: &str = "Nothing on this map explains these changes.";

/// A hunk as it was shown. It holds the text, so one that changed since is
/// another hunk: nobody has read or accepted it yet.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct HunkKey {
    file: usize,
    base: (usize, usize),
    /// Whether the file goes; `new` is the text that goes with it then.
    deletes: bool,
    new: String,
}

impl HunkKey {
    /// The key of hunk `hunk` of `file`, the review's file `index`.
    pub(super) fn of(index: usize, file: &ReviewFile, hunk: usize) -> Self {
        let d = file.hunks[hunk].diff;
        let deletes = file.deletes();
        let new = if deletes {
            &file.before_lines
        } else {
            &file.after_lines
        };
        let rows = own_rows(file, d);
        let new = new.iter().skip(rows.start).take(rows.len());
        Self {
            file: index,
            base: (d.old_start, d.old_count),
            deletes,
            new: new.flat_map(|line| [line.as_str(), "\n"]).collect(),
        }
    }
}

/// What the card of a file that goes says, beside its [`REMOVED_ICON`].
const REMOVED: &str = "removed file";
const REMOVED_ICON: &str = "−";

/// The nodes that already said yes to a hunk.
pub(super) type Answered = BTreeSet<(String, HunkKey)>;

/// One hunk a node asks about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Asked {
    pub(super) hunk: usize,
    /// The node's lines when it asks about them alone, because other nodes
    /// still ask about the rest; `None` for the whole hunk.
    pub(super) lines: Option<FlowLines>,
}

/// A review, the map of it, and what its nodes were told.
#[derive(Clone, Copy)]
pub(super) struct Asking<'a> {
    pub(super) flow: &'a FlowSession,
    pub(super) review: &'a ReviewSession,
    pub(super) answered: &'a Answered,
}

/// Whether `target` names file `path` of a review, in full or from the
/// project's folder.
pub(super) fn names(target: &Path, path: &Path) -> bool {
    path == target || path.ends_with(target)
}

/// The file of `review` that `node` points into.
pub(super) fn file_of(node: &FlowNodeState, review: &ReviewSession) -> Option<usize> {
    match &node.target {
        FlowTarget::Review {
            review: id,
            file: Some(target),
            ..
        } if *id == review.id => review.files.iter().position(|f| names(target, &f.path)),
        _ => None,
    }
}

/// The hunks of `file` that `node` names itself; `None` for a node of the
/// whole file.
fn own_hunks(node: &FlowNodeState, file: &ReviewFile) -> Option<Vec<usize>> {
    match node.target {
        FlowTarget::Review {
            lines: Some(lines), ..
        } => Some(file.hunks_on(lines.side, lines.first, lines.last)),
        FlowTarget::Review {
            hunk: Some(hunk), ..
        } => Some(Vec::from_iter((hunk < file.hunks.len()).then_some(hunk))),
        _ => None,
    }
}

/// The nodes among `nodes` that own each hunk of file `index` of `review`.
fn owners<'a>(
    nodes: impl Iterator<Item = &'a FlowNodeState>,
    review: &ReviewSession,
    index: usize,
) -> Vec<Vec<&'a FlowNodeState>> {
    let file = &review.files[index];
    let mut owners = vec![Vec::new(); file.hunks.len()];
    let mut whole = None;
    for node in nodes.filter(|n| file_of(n, review) == Some(index)) {
        match own_hunks(node, file) {
            Some(hunks) => hunks.into_iter().for_each(|h| owners[h].push(node)),
            None => whole = whole.or(Some(node)),
        }
    }
    for left in owners.iter_mut().filter(|o| o.is_empty()) {
        left.extend(whole);
    }
    owners
}

impl Asking<'_> {
    fn has_answered(&self, node: &FlowNodeState, key: &HunkKey) -> bool {
        self.answered.contains(&(node.id.clone(), key.clone()))
    }

    /// The hunks node `id` asks about, with its file, whatever was decided.
    pub(super) fn asked(&self, id: &str) -> Option<(usize, Vec<Asked>)> {
        let node = self.flow.nodes.iter().find(|n| n.id == id)?;
        let index = file_of(node, self.review)?;
        let file = &self.review.files[index];
        let owners = owners(self.flow.nodes.iter(), self.review, index);
        let mine = owners.iter().enumerate();
        let mine = mine.filter(|(_, nodes)| nodes.iter().any(|n| n.id == id));
        let asked = mine.map(|(hunk, nodes)| {
            let key = HunkKey::of(index, file, hunk);
            let last = nodes
                .iter()
                .all(|n| n.id == id || self.has_answered(n, &key));
            let lines = match node.target {
                FlowTarget::Review { lines, .. } if !last => lines,
                _ => None,
            };
            Asked { hunk, lines }
        });
        Some((index, asked.collect()))
    }

    /// Whether every node that asks about hunk `hunk` of file `index` said
    /// yes to it.
    pub(super) fn is_agreed(&self, index: usize, hunk: usize) -> bool {
        let owners = owners(self.flow.nodes.iter(), self.review, index);
        let key = HunkKey::of(index, &self.review.files[index], hunk);
        owners[hunk].iter().all(|n| self.has_answered(n, &key))
    }

    /// Whether node `id` still waits for an answer.
    fn waits(&self, id: &str) -> bool {
        let Some((index, asked)) = self.asked(id) else {
            return false;
        };
        let file = &self.review.files[index];
        asked.iter().any(|a| {
            let pending = file.hunks[a.hunk].decision == HunkDecision::Pending;
            let said = (id.to_owned(), HunkKey::of(index, file, a.hunk));
            // All said yes and it still waits: the nodes changed since.
            pending && (!self.answered.contains(&said) || self.is_agreed(index, a.hunk))
        })
    }

    /// Ruvi's mark on each node (decision 0130). `running` are the files that
    /// can run once accepted, by index.
    pub(super) fn marks(&self, running: &BTreeSet<usize>) -> BTreeMap<String, FlowMark> {
        let ids = self.flow.nodes.iter().map(|n| &n.id);
        ids.filter_map(|id| Some((id.clone(), self.mark(id, running)?)))
            .collect()
    }

    fn mark(&self, id: &str, running: &BTreeSet<usize>) -> Option<FlowMark> {
        let (index, asked) = self.asked(id)?;
        if asked.is_empty() {
            return None;
        }
        let hunks = &self.review.files[index].hunks;
        let is_rejected = |a: &Asked| hunks[a.hunk].decision == HunkDecision::Rejected;
        let waits = self.waits(id);
        if waits && running.contains(&index) {
            // Before a rejection of another part: this one could still run.
            Some(FlowMark::CanRun)
        } else if asked.iter().any(is_rejected) {
            Some(FlowMark::Rejected)
        } else {
            (!waits).then_some(FlowMark::Accepted)
        }
    }

    /// The first node that waits for an answer after `from`, in the order of
    /// the lesson, starting over at its end.
    pub(super) fn next_waiting(&self, from: &str) -> Option<String> {
        let lesson = self.flow.lesson();
        let at = lesson.iter().position(|id| *id == from);
        let (before, after) = lesson.split_at(at.map_or(0, |i| i + 1));
        let mut order = after.iter().chain(before);
        order.find(|id| self.waits(id)).map(|id| (*id).to_owned())
    }
}

/// The hunks node `node` of `flow` asks about in file `index`, in order.
pub(super) fn hunks_of(
    flow: &FlowSession,
    review: &ReviewSession,
    index: usize,
    node: &FlowNodeState,
) -> Vec<usize> {
    let owners = owners(flow.nodes.iter(), review, index);
    let owners = owners.iter().enumerate();
    let mine = owners.filter(|(_, nodes)| nodes.iter().any(|n| n.id == node.id));
    mine.map(|(hunk, _)| hunk).collect()
}

/// The nodes for the changes of `review` that no node of the plugin in
/// `flow` owns, one per file.
pub(super) fn rest_nodes(flow: &FlowSession, review: &ReviewSession) -> Vec<FlowNodeState> {
    let from_plugin = |n: &&FlowNodeState| !n.id.starts_with(HOST_NODE_PREFIX);
    let left = |index: usize| {
        let nodes = flow.nodes.iter().filter(from_plugin);
        let owners = owners(nodes, review, index);
        owners.iter().filter(|nodes| nodes.is_empty()).count()
    };
    let files = (0..review.files.len()).map(|index| (index, left(index)));
    let files = files.filter(|(_, left)| *left > 0);
    files
        .map(|(index, left)| rest_node(review, index, left))
        .collect()
}

/// The node for the `left` changes of file `index` that no other explains.
fn rest_node(review: &ReviewSession, index: usize, left: usize) -> FlowNodeState {
    let file = &review.files[index];
    let path = &file.path;
    let shown = path.strip_prefix(&review.root).unwrap_or(path);
    let title = shown.display().to_string();
    FlowNodeState {
        id: format!("{HOST_NODE_PREFIX}{index}"),
        title: title.chars().take(MAX_NODE_TITLE_CHARS).collect(),
        body: REST_BODY.to_owned(),
        kind: FlowNodeKind::Question,
        target: FlowTarget::Review {
            review: review.id,
            file: Some(path.clone()),
            hunk: None,
            lines: None,
            layout: None,
        },
        actions: Vec::new(),
        group: Some(REST_GROUP.to_owned()),
        tags: Vec::new(),
        card: Some(FlowCardState {
            lines: vec![vec![if file.deletes() {
                FlowSpan {
                    text: format!("{REMOVED_ICON} {REMOVED}"),
                    style: FlowStyle::Risk,
                    ..FlowSpan::default()
                }
            } else {
                FlowSpan {
                    text: format!("{left} change{}", if left == 1 { "" } else { "s" }),
                    style: FlowStyle::Muted,
                    ..FlowSpan::default()
                }
            }]],
            ..FlowCardState::default()
        }),
    }
}

#[cfg(test)]
#[path = "map_owners_tests.rs"]
mod tests;
