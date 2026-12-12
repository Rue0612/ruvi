//! Crash bookkeeping for one plugin: backoff, then quarantine.
//!
//! Pure state with the clock passed in, so the policy is easy to test. A
//! plugin that dies is not restarted by a timer: the supervisor asks
//! [`Health::gate`] the next time the plugin is *used*, which keeps an unused
//! plugin from costing anything.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use super::options::RestartPolicy;

/// Whether a plugin may be started now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gate {
    /// Start it.
    Open,
    /// It crashed recently; try again after this long.
    Wait(Duration),
    /// It crashed too often. Only [`Health::reset`] lets it start again.
    Quarantined,
}

/// What a crash led to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// The plugin may be started again after this long.
    RestartAfter(Duration),
    /// The plugin was quarantined by this crash.
    Quarantine {
        /// Crashes inside the window, including this one.
        crashes: usize,
    },
}

/// The crash history of one plugin.
#[derive(Clone, Debug)]
pub struct Health {
    policy: RestartPolicy,
    crashes: VecDeque<Instant>,
    quarantined: bool,
}

impl Health {
    /// A plugin that never crashed.
    #[must_use]
    pub const fn new(policy: RestartPolicy) -> Self {
        Self {
            policy,
            crashes: VecDeque::new(),
            quarantined: false,
        }
    }

    fn expire(&mut self, now: Instant) {
        while let Some(&oldest) = self.crashes.front() {
            if now.saturating_duration_since(oldest) > self.policy.window {
                self.crashes.pop_front();
            } else {
                break;
            }
        }
    }

    fn backoff(&self, crashes: usize) -> Duration {
        let doublings = u32::try_from(crashes.saturating_sub(1)).unwrap_or(u32::MAX);
        let factor = 2_u32.saturating_pow(doublings.min(31));
        self.policy
            .backoff_initial
            .saturating_mul(factor)
            .min(self.policy.backoff_max)
    }

    /// Whether the plugin may start at `now`.
    pub fn gate(&mut self, now: Instant) -> Gate {
        if self.quarantined {
            return Gate::Quarantined;
        }
        self.expire(now);
        let Some(&last) = self.crashes.back() else {
            return Gate::Open;
        };
        let wait = self.backoff(self.crashes.len());
        let ready_at = last + wait;
        if now >= ready_at {
            Gate::Open
        } else {
            Gate::Wait(ready_at - now)
        }
    }

    /// Records that the plugin died (or failed to start) at `now`.
    pub fn record_crash(&mut self, now: Instant) -> Verdict {
        self.expire(now);
        self.crashes.push_back(now);
        let crashes = self.crashes.len();
        let allowed = usize::try_from(self.policy.max_restarts).unwrap_or(usize::MAX);
        if crashes > allowed {
            self.quarantined = true;
            Verdict::Quarantine { crashes }
        } else {
            Verdict::RestartAfter(self.backoff(crashes))
        }
    }

    /// Whether the plugin is quarantined.
    #[must_use]
    pub const fn is_quarantined(&self) -> bool {
        self.quarantined
    }

    /// Forgets every crash and lifts a quarantine.
    pub fn reset(&mut self) {
        self.crashes.clear();
        self.quarantined = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy() -> RestartPolicy {
        RestartPolicy {
            max_restarts: 2,
            window: Duration::from_secs(60),
            backoff_initial: Duration::from_secs(1),
            backoff_max: Duration::from_secs(3),
        }
    }

    #[test]
    fn a_healthy_plugin_may_start() {
        let mut h = Health::new(policy());
        assert_eq!(h.gate(Instant::now()), Gate::Open);
    }

    #[test]
    fn a_crash_makes_the_next_start_wait_with_growing_backoff() {
        let t0 = Instant::now();
        let mut h = Health::new(policy());
        assert_eq!(
            h.record_crash(t0),
            Verdict::RestartAfter(Duration::from_secs(1))
        );
        assert_eq!(h.gate(t0), Gate::Wait(Duration::from_secs(1)));
        assert_eq!(h.gate(t0 + Duration::from_secs(1)), Gate::Open);

        let t1 = t0 + Duration::from_secs(2);
        assert_eq!(
            h.record_crash(t1),
            Verdict::RestartAfter(Duration::from_secs(2))
        );
        assert_eq!(
            h.gate(t1 + Duration::from_millis(500)),
            Gate::Wait(Duration::from_millis(1500))
        );
    }

    #[test]
    fn backoff_stops_growing_at_the_cap() {
        let mut h = Health::new(RestartPolicy {
            max_restarts: 10,
            ..policy()
        });
        let t = Instant::now();
        let waits: Vec<Duration> = (0..5)
            .map(|_| match h.record_crash(t) {
                Verdict::RestartAfter(d) => d,
                Verdict::Quarantine { .. } => panic!("not yet"),
            })
            .collect();
        assert_eq!(
            waits,
            [1, 2, 3, 3, 3].map(Duration::from_secs),
            "doubles, then holds at backoff_max"
        );
    }

    #[test]
    fn too_many_crashes_in_the_window_quarantine_the_plugin() {
        let t = Instant::now();
        let mut h = Health::new(policy());
        assert!(matches!(h.record_crash(t), Verdict::RestartAfter(_)));
        assert!(matches!(h.record_crash(t), Verdict::RestartAfter(_)));
        assert_eq!(h.record_crash(t), Verdict::Quarantine { crashes: 3 });
        assert!(h.is_quarantined());
        assert_eq!(
            h.gate(t + Duration::from_secs(3600)),
            Gate::Quarantined,
            "time does not lift a quarantine"
        );
    }

    #[test]
    fn crashes_outside_the_window_are_forgotten() {
        let t = Instant::now();
        let mut h = Health::new(policy());
        h.record_crash(t);
        h.record_crash(t);
        let later = t + Duration::from_secs(61);
        assert_eq!(h.gate(later), Gate::Open);
        assert_eq!(
            h.record_crash(later),
            Verdict::RestartAfter(Duration::from_secs(1)),
            "counts as the first crash again"
        );
    }

    #[test]
    fn reset_lifts_a_quarantine() {
        let t = Instant::now();
        let mut h = Health::new(RestartPolicy {
            max_restarts: 0,
            ..policy()
        });
        assert!(matches!(h.record_crash(t), Verdict::Quarantine { .. }));
        h.reset();
        assert_eq!(h.gate(t), Gate::Open);
        assert!(!h.is_quarantined());
    }
}
