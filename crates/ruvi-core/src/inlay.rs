//! Inlay hints: virtual text drawn inside a line (types, parameter names).
//!
//! The buffer keeps them anchored while the text changes; the language server
//! layer replaces them when it has a new answer. The display map lays them
//! out, and they are never part of the text.

use std::sync::Arc;

use crate::display_map::InlaySpan;
use crate::tx::{ChangeSet, Gravity};

/// The hints of one buffer.
#[derive(Clone, Debug, Default)]
pub struct Inlays {
    /// Sorted by position.
    spans: Arc<Vec<InlaySpan>>,
    /// Bumped when the set is replaced (not when edits only move it).
    generation: u64,
}

impl Inlays {
    /// The hints, sorted by byte position.
    #[must_use]
    pub const fn spans(&self) -> &Arc<Vec<InlaySpan>> {
        &self.spans
    }

    /// Changes whenever the set is replaced by a different one.
    #[must_use]
    pub const fn generation(&self) -> u64 {
        self.generation
    }

    /// Replaces the set; returns whether it differs. Hints at one position
    /// keep the order given.
    pub(crate) fn replace(&mut self, mut spans: Vec<InlaySpan>) -> bool {
        spans.sort_by_key(|s| s.pos);
        if *self.spans == spans {
            return false;
        }
        self.spans = Arc::new(spans);
        self.generation += 1;
        true
    }

    /// Carries the hints over `changes`. A hint inside replaced text goes; one
    /// where text is typed moves after it.
    pub(crate) fn apply(&mut self, changes: &ChangeSet) {
        if self.spans.is_empty() {
            return;
        }
        let spans = Arc::make_mut(&mut self.spans);
        spans.retain(|s| {
            !changes
                .edits()
                .iter()
                .any(|e| e.start < s.pos && s.pos < e.old_end)
        });
        for span in spans {
            span.pos = changes.map_offset(span.pos, Gravity::Right);
        }
    }
}
