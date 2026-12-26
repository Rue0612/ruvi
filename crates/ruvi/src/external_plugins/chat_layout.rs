//! The rows of a chat tab, laid out once and then only where it changed.

use std::cell::Ref;

use ruvi_core::chat::{ChatDelta, ChatLayout};

use super::ChatTab;

/// Cached [`ChatLayout`] for one tab, keyed by `(log.version(), width)`.
#[derive(Clone, Debug, Default)]
pub(super) struct CachedLayout {
    pub(super) version: u64,
    pub(super) width: u16,
    pub(super) valid: bool,
    pub(super) layout: ChatLayout,
    #[cfg(test)]
    pub(super) full_rebuilds: usize,
    #[cfg(test)]
    pub(super) incremental_updates: usize,
}

impl ChatTab {
    /// Returns the cached [`ChatLayout`] for `width`, rebuilding it only when
    /// the cached `(version, width)` does not match.
    pub(super) fn layout_for(&self, width: u16) -> Ref<'_, ChatLayout> {
        let version = self.log.version();
        let needs_rebuild = {
            let cache = self.layout_cache.borrow();
            !(cache.valid && cache.version == version && cache.width == width)
        };
        if needs_rebuild {
            let mut cache = self.layout_cache.borrow_mut();
            cache.layout = ChatLayout::new(self.log.blocks(), width);
            cache.version = version;
            cache.width = width;
            cache.valid = true;
            #[cfg(test)]
            {
                cache.full_rebuilds += 1;
            }
        }
        Ref::map(self.layout_cache.borrow(), |c| &c.layout)
    }

    /// Updates the cached layout incrementally for `delta` when it was already
    /// built at `(prev_version, width)`, or rebuilds it once if stale/resized.
    pub(super) fn update_layout_for_delta(
        &mut self,
        width: u16,
        prev_version: u64,
        delta: ChatDelta,
    ) {
        if delta == ChatDelta::None {
            return;
        }
        let place = self.place(width, delta);
        let version = self.log.version();
        let cache = self.layout_cache.get_mut();
        if cache.valid && cache.width == width && cache.version == prev_version {
            cache.layout.apply_delta(self.log.blocks(), width, delta);
            cache.version = version;
            #[cfg(test)]
            {
                cache.incremental_updates += 1;
            }
        } else {
            cache.layout = ChatLayout::new(self.log.blocks(), width);
            cache.version = version;
            cache.width = width;
            cache.valid = true;
            #[cfg(test)]
            {
                cache.full_rebuilds += 1;
            }
        }
        if let Some((block, offset)) = place {
            let layout = &self.layout_cache.get_mut().layout;
            let last = layout.height(block).saturating_sub(1);
            let cursor = layout.starts[block] + offset.min(last);
            let view = &mut self.view;
            view.top = (view.top + cursor).saturating_sub(view.cursor);
            view.cursor = cursor;
        }
    }

    /// The selected block and the cursor's row in it, when `delta` may move
    /// the rows under a selection that stays.
    fn place(&self, width: u16, delta: ChatDelta) -> Option<(usize, usize)> {
        let cache = self.layout_cache.borrow();
        let moves = matches!(delta, ChatDelta::Written { .. } | ChatDelta::Updated { .. });
        if !moves || !cache.valid || cache.width != width {
            return None;
        }
        let block = self.view.selected(&cache.layout)?;
        Some((block, self.view.cursor - cache.layout.starts[block]))
    }
}
