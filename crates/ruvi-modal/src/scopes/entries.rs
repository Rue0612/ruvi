//! Listing every binding of a [`KeymapRegistry`].

use super::{KeyScope, KeymapEntry, KeymapRegistry};
use crate::actions::Action;

impl KeymapRegistry {
    /// Returns all entries across all scopes for picker introspection (`<leader>sk`).
    #[must_use]
    pub fn all_entries(&self) -> Vec<(KeyScope, KeymapEntry)> {
        self.entries(false)
    }

    /// The keys bound to nothing, which also turns a built-in Vim key off.
    #[must_use]
    pub fn disabled_entries(&self) -> Vec<(KeyScope, KeymapEntry)> {
        self.entries(true)
    }

    fn entries(&self, disabled: bool) -> Vec<(KeyScope, KeymapEntry)> {
        let mut out = Vec::new();
        for (scope, map) in &self.bindings {
            for (seq, (action, desc)) in map {
                if (*action == Action::NoOp) == disabled {
                    out.push((
                        scope.clone(),
                        KeymapEntry {
                            sequence: seq.clone(),
                            action: action.clone(),
                            description: desc.clone(),
                        },
                    ));
                }
            }
        }
        out
    }
}
