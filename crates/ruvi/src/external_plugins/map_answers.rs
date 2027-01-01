//! Ruvi's marks on the map of a review (decision 0130): how each node was
//! answered, and which ones still wait and can run once accepted.
//!
//! They only show. What a yes applies, and what is asked before that, comes
//! from the review itself.

use ruvi_core::flow::FlowSession;
use ruvi_core::review::{HunkDecision, ReviewSession};

use super::arrivals::review_of;
use super::flow::PluginFlows;
use super::manifest_cache::ManifestCache;
use super::map_cards::is_cards;
use super::map_owners::{Answered, Asking};
use super::map_tab::MapTab;
use super::review::PluginReviews;
use super::review_runs::{BuildFiles, needs_build_files_for_waiting, waiting_files};

/// What the marks of a map were made from. They are made again only when it
/// changes, since this reads manifests from the disk. One that another
/// program changes meanwhile counts from the next answer or edit on, but the
/// files it names in other folders only once the map is opened again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct MarkedAt {
    flow: u64,
    review: u64,
    /// How many yeses the nodes were given.
    answered: usize,
    /// The edits and the decisions of each file.
    files: Vec<(u64, Vec<HunkDecision>)>,
}

impl MarkedAt {
    fn new(flow: &FlowSession, review: &ReviewSession, answered: &Answered) -> Self {
        let files = review.files.iter().map(|file| {
            let decisions = file.hunks.iter().map(|h| h.decision);
            (file.edits(), decisions.collect())
        });
        Self {
            flow: flow.revision(),
            review: review.revision,
            answered: answered.len(),
            files: files.collect(),
        }
    }
}

/// Marks the nodes of the map in `tab`, when it is a review's. Returns
/// whether a mark changed.
pub(super) fn sync(
    tab: &mut MapTab,
    flows: &mut PluginFlows,
    reviews: &PluginReviews,
    manifests: &mut ManifestCache,
) -> bool {
    let Some(flow) = flows.session_mut(tab.flow).filter(|s| !is_cards(s)) else {
        return false;
    };
    let id = review_of(flow);
    let mut open = reviews.store().sessions().iter();
    let Some(review) = open.find(|r| Some(r.id) == id) else {
        return false;
    };
    if tab.marked.as_ref() == Some(&MarkedAt::new(flow, review, &tab.answered)) {
        return false;
    }
    let asking = Asking {
        flow,
        review,
        answered: &tab.answered,
    };
    let marks = if let Some(reading) = reviews.reading(review.id) {
        let marks = asking.marks(&reading.running()).into_iter();
        marks.map(|(id, mark)| (id, mark.as_read())).collect()
    } else if !needs_build_files_for_waiting(review) {
        asking.marks(&waiting_files(review, &BuildFiles::default()))
    } else if let Some(build_files) = manifests.get_or_request(&review.root) {
        asking.marks(&waiting_files(review, build_files))
    } else {
        // Render initial marks immediately using path and ancestor manifest
        // checks; the background scan refreshes them via `on_manifests_scanned`.
        asking.marks(&waiting_files(review, &BuildFiles::default()))
    };
    let changed = flow.set_marks(marks) && {
        // What is over the steps counts the files that can run.
        let _ = flow.lay_told();
        true
    };
    tab.marked = Some(MarkedAt::new(flow, review, &tab.answered));
    changed
}

#[cfg(test)]
#[path = "map_answers_tests.rs"]
mod tests;
