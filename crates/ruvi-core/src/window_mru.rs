//! Most-recently-used order of windows across all tabpages, behind the
//! Alt+Tab-like `window.switch_recent` action (`<S-Tab>` in Normal mode).
//!
//! One press focuses the previously used window. Presses that follow each
//! other within [`SWITCH_CHAIN_TIMEOUT`] walk further back through the order
//! as it was when the chain started, so the windows passed on the way do not
//! reshuffle it. After every press the order is the start order with the
//! chosen window moved to the front, so once the presses pause the choice is
//! committed and the window that was left becomes the next press's target.

use std::time::{Duration, Instant};

use crate::editor::WindowId;

/// Longest pause between two presses that still continues one switch chain
/// (`:help window-switch` states it; keep the two in sync).
pub const SWITCH_CHAIN_TIMEOUT: Duration = Duration::from_millis(600);

/// Fewest live windows that leave something to switch to.
const MIN_SWITCHABLE_WINDOWS: usize = 2;

/// An in-progress run of quick presses.
#[derive(Debug, Clone)]
struct SwitchChain {
    /// The MRU order when the chain started, most recent first.
    snapshot: Vec<WindowId>,
    /// Index in `snapshot` of the window the last press focused.
    index: usize,
    /// When the last press happened.
    last_press: Instant,
}

/// Windows ordered from most to least recently focused.
#[derive(Debug, Clone)]
pub struct WindowMru {
    order: Vec<WindowId>,
    chain: Option<SwitchChain>,
}

impl WindowMru {
    /// Starts the order with the first window.
    #[must_use]
    pub fn new(first: WindowId) -> Self {
        Self {
            order: vec![first],
            chain: None,
        }
    }

    /// Windows from most to least recently focused.
    #[must_use]
    pub fn order(&self) -> &[WindowId] {
        &self.order
    }

    /// Moves `id` to the front, dropping windows for which `is_live` is false.
    pub fn record(&mut self, id: WindowId, is_live: impl Fn(WindowId) -> bool) {
        self.order.retain(|&w| w != id && is_live(w));
        self.order.insert(0, id);
    }

    /// Picks the window one press of `window.switch_recent` goes to and puts
    /// it at the front of the order (see the module docs).
    ///
    /// `active` is the focused window and `now` the time of the press.
    /// Windows for which `is_live` is false are skipped. Returns `None` when
    /// there is no other live window.
    pub fn switch_target(
        &mut self,
        active: WindowId,
        now: Instant,
        is_live: impl Fn(WindowId) -> bool,
    ) -> Option<WindowId> {
        let continues = self.chain.as_ref().is_some_and(|chain| {
            now.saturating_duration_since(chain.last_press) <= SWITCH_CHAIN_TIMEOUT
                && chain.snapshot.get(chain.index) == Some(&active)
        });
        let mut chain = match self.chain.take() {
            Some(chain) if continues => chain,
            _ => self.start_chain(active, now, &is_live)?,
        };

        let len = chain.snapshot.len();
        let target = (1..len)
            .map(|step| (chain.index + step) % len)
            .find(|&i| is_live(chain.snapshot[i]))?;
        chain.index = target;
        chain.last_press = now;

        let id = chain.snapshot[target];
        self.order.clone_from(&chain.snapshot);
        self.order.retain(|&w| w != id && is_live(w));
        self.order.insert(0, id);
        self.chain = Some(chain);
        Some(id)
    }

    /// A new chain over the live windows, with `active` first and the
    /// cursor on it, so the first step lands on the window used before it.
    fn start_chain(
        &self,
        active: WindowId,
        now: Instant,
        is_live: &impl Fn(WindowId) -> bool,
    ) -> Option<SwitchChain> {
        let mut snapshot = vec![active];
        snapshot.extend(
            self.order
                .iter()
                .copied()
                .filter(|&w| w != active && is_live(w)),
        );
        (snapshot.len() >= MIN_SWITCHABLE_WINDOWS).then_some(SwitchChain {
            snapshot,
            index: 0,
            last_press: now,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: WindowId = WindowId(1);
    const B: WindowId = WindowId(2);
    const C: WindowId = WindowId(3);

    fn all_live(_: WindowId) -> bool {
        true
    }

    /// Order after focusing A, then B, then C: [C, B, A].
    fn mru_abc() -> WindowMru {
        let mut mru = WindowMru::new(A);
        mru.record(B, all_live);
        mru.record(C, all_live);
        mru
    }

    #[test]
    fn record_moves_to_front_without_duplicates() {
        let mut mru = mru_abc();
        mru.record(A, all_live);
        assert_eq!(mru.order(), &[A, C, B]);
    }

    #[test]
    fn record_drops_closed_windows() {
        let mut mru = mru_abc();
        mru.record(A, |w| w != B);
        assert_eq!(mru.order(), &[A, C]);
    }

    /// One press goes to the previous window; a second press after a pause
    /// goes back, like Alt+Tab toggling between the last two windows.
    #[test]
    fn single_presses_toggle_between_last_two() {
        let mut mru = mru_abc();
        let t0 = Instant::now();
        assert_eq!(mru.switch_target(C, t0, all_live), Some(B));
        assert_eq!(mru.order(), &[B, C, A]);
        let later = t0 + SWITCH_CHAIN_TIMEOUT * 2;
        assert_eq!(mru.switch_target(B, later, all_live), Some(C));
        assert_eq!(mru.order(), &[C, B, A]);
    }

    /// Quick presses walk back through the start order; the windows passed on
    /// the way keep their place, and the chosen one goes to the front.
    #[test]
    fn quick_presses_go_further_back_and_commit_the_choice() {
        let mut mru = mru_abc();
        let t0 = Instant::now();
        let quick = SWITCH_CHAIN_TIMEOUT / 2;
        assert_eq!(mru.switch_target(C, t0, all_live), Some(B));
        assert_eq!(mru.switch_target(B, t0 + quick, all_live), Some(A));
        assert_eq!(mru.order(), &[A, C, B]);
        // After the pause, one press returns to the window the chain left.
        let later = t0 + quick + SWITCH_CHAIN_TIMEOUT * 2;
        assert_eq!(mru.switch_target(A, later, all_live), Some(C));
    }

    #[test]
    fn quick_presses_wrap_to_the_start_window() {
        let mut mru = mru_abc();
        let t0 = Instant::now();
        let quick = SWITCH_CHAIN_TIMEOUT / 2;
        mru.switch_target(C, t0, all_live);
        mru.switch_target(B, t0 + quick, all_live);
        assert_eq!(mru.switch_target(A, t0 + quick * 2, all_live), Some(C));
        assert_eq!(mru.order(), &[C, B, A]);
    }

    /// A focus change by other means (e.g. `<C-w>w`) between presses starts
    /// a new chain from the window now focused.
    #[test]
    fn other_focus_change_breaks_the_chain() {
        let mut mru = mru_abc();
        let t0 = Instant::now();
        assert_eq!(mru.switch_target(C, t0, all_live), Some(B));
        mru.record(A, all_live);
        let quick = SWITCH_CHAIN_TIMEOUT / 2;
        assert_eq!(mru.switch_target(A, t0 + quick, all_live), Some(B));
    }

    #[test]
    fn closed_windows_are_skipped() {
        let mut mru = mru_abc();
        assert_eq!(mru.switch_target(C, Instant::now(), |w| w != B), Some(A));
    }

    #[test]
    fn nothing_to_switch_to_with_one_window() {
        let mut mru = WindowMru::new(A);
        assert_eq!(mru.switch_target(A, Instant::now(), all_live), None);
        assert_eq!(mru.order(), &[A]);
    }
}
