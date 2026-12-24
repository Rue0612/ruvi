//! The language server progress window (`[lsp_progress]`), like
//! fidget.nvim: what each server is busy with (`cargo clippy`, `Indexing`),
//! in the bottom-right corner, with a spinner while it runs and a done mark
//! for a moment after it ends.
//!
//! [`ProgressTracker`] turns the servers' `$/progress` events into the
//! [`ProgressSnapshot`] the renderer draws. It runs on the editor thread and
//! does nothing until a server reports progress.

use std::time::{Duration, Instant};

use ruvi_core::editor::EditorState;
use ruvi_core::overlays::{ProgressGroup, ProgressItem, ProgressSnapshot};
use ruvi_protocols::lsp::progress::{ProgressEvent, ProgressKind};

/// Time between two spinner frames (fidget.nvim's `dots` spinner rate).
pub const SPINNER_FRAME: Duration = Duration::from_millis(80);

/// Most pieces of work kept at once; past that the oldest is dropped, so a
/// server that never ends its work cannot fill memory or the screen.
const MAX_ITEMS: usize = 16;

/// Shown when a server gives no detail (fidget.nvim's wording).
const IN_PROGRESS_MESSAGE: &str = "In progress...";
/// Shown for finished work without a final detail.
const COMPLETED_MESSAGE: &str = "Completed";

/// One piece of work a server reported.
#[derive(Clone, Debug)]
struct Work {
    server: String,
    token: String,
    title: String,
    message: Option<String>,
    percentage: Option<u32>,
    /// When the server ended it; it leaves after the linger time.
    ended: Option<Instant>,
}

impl Work {
    fn item(&self) -> ProgressItem {
        let done = self.ended.is_some();
        let detail = self.message.as_deref().unwrap_or(if done {
            COMPLETED_MESSAGE
        } else {
            IN_PROGRESS_MESSAGE
        });
        let message = match self.percentage {
            Some(p) if !done => format!("{detail} ({p}%)"),
            _ => detail.to_owned(),
        };
        ProgressItem {
            title: self.title.clone(),
            message,
            done,
        }
    }
}

/// The running and just finished work of every server.
#[derive(Debug)]
pub struct ProgressTracker {
    work: Vec<Work>,
    /// How long finished work stays on the screen.
    linger: Duration,
    /// Start of the spinner animation.
    epoch: Instant,
}

impl ProgressTracker {
    /// A tracker that keeps finished work on the screen for `linger`.
    #[must_use]
    pub fn new(linger: Duration, now: Instant) -> Self {
        Self {
            work: Vec::new(),
            linger,
            epoch: now,
        }
    }

    /// Applies one event. A report or end for work that never began is
    /// ignored: there is no title to show.
    pub fn apply(&mut self, event: ProgressEvent, now: Instant) {
        let found = self
            .work
            .iter()
            .position(|w| w.server == event.server && w.token == event.token);
        match (event.kind, found) {
            (
                ProgressKind::Begin {
                    title,
                    message,
                    percentage,
                },
                found,
            ) => {
                if let Some(i) = found {
                    self.work.remove(i);
                }
                if self.work.len() == MAX_ITEMS {
                    self.work.remove(0);
                }
                self.work.push(Work {
                    server: event.server,
                    token: event.token,
                    title,
                    message,
                    percentage,
                    ended: None,
                });
            }
            (
                ProgressKind::Report {
                    message,
                    percentage,
                },
                Some(i),
            ) => {
                let work = &mut self.work[i];
                if message.is_some() {
                    work.message = message;
                }
                if percentage.is_some() {
                    work.percentage = percentage;
                }
            }
            (ProgressKind::End { message }, Some(i)) => {
                let work = &mut self.work[i];
                work.message = message;
                work.ended = Some(now);
            }
            (ProgressKind::Report { .. } | ProgressKind::End { .. }, None) => {}
        }
    }

    /// Removes finished work that has lingered long enough. Returns whether
    /// anything was removed.
    pub fn expire(&mut self, now: Instant) -> bool {
        let before = self.work.len();
        let linger = self.linger;
        self.work.retain(|w| {
            w.ended
                .is_none_or(|ended| now.duration_since(ended) < linger)
        });
        self.work.len() != before
    }

    /// What to draw now; `None` when there is no work to show.
    #[must_use]
    pub fn snapshot(&self, now: Instant) -> Option<ProgressSnapshot> {
        if self.work.is_empty() {
            return None;
        }
        let mut groups: Vec<ProgressGroup> = Vec::new();
        for work in &self.work {
            let item = work.item();
            match groups.iter_mut().find(|g| g.name == work.server) {
                Some(group) => group.items.push(item),
                None => groups.push(ProgressGroup {
                    name: work.server.clone(),
                    items: vec![item],
                }),
            }
        }
        let frames = now.duration_since(self.epoch).as_millis() / SPINNER_FRAME.as_millis();
        Some(ProgressSnapshot {
            groups,
            frame: usize::try_from(frames).unwrap_or_default(),
        })
    }

    /// When the window next changes by itself: the next spinner frame while
    /// work runs, else when the oldest finished work leaves. `None` when
    /// there is nothing on the screen, so an idle editor sleeps.
    #[must_use]
    pub fn next_change(&self, now: Instant) -> Option<Instant> {
        if self.work.iter().any(|w| w.ended.is_none()) {
            return Some(now + SPINNER_FRAME);
        }
        self.work
            .iter()
            .filter_map(|w| w.ended)
            .min()
            .map(|ended| ended + self.linger)
    }
}

/// Shared progress overlay controller owned by the editor runtime so both
/// language servers and background package jobs publish into the same
/// bottom-right [`ProgressSnapshot`].
#[derive(Debug)]
pub struct ProgressOverlay {
    tracker: ProgressTracker,
    shown: Option<ProgressSnapshot>,
}

impl ProgressOverlay {
    /// Creates an overlay whose finished items linger for `linger`.
    #[must_use]
    pub fn new(linger: Duration, now: Instant) -> Self {
        Self {
            tracker: ProgressTracker::new(linger, now),
            shown: None,
        }
    }

    /// Applies one progress event from any source (LSP server or `"packages"`).
    pub fn apply(&mut self, event: ProgressEvent, now: Instant) {
        self.tracker.apply(event, now);
    }

    /// Expires finished work and updates the editor snapshot when it changed.
    pub fn update(&mut self, editor: &mut EditorState, now: Instant) -> bool {
        self.tracker.expire(now);
        let snapshot = self.tracker.snapshot(now);
        if snapshot == self.shown {
            return false;
        }
        editor.set_progress(snapshot.clone());
        self.shown = snapshot;
        true
    }

    /// Next spinner frame or linger expiry, or `None` when idle.
    #[must_use]
    pub fn deadline(&self, now: Instant) -> Option<Instant> {
        self.tracker.next_change(now)
    }

    /// The snapshot last published to the editor.
    #[cfg(test)]
    #[must_use]
    pub const fn shown(&self) -> Option<&ProgressSnapshot> {
        self.shown.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINGER: Duration = Duration::from_secs(3);

    fn event(server: &str, token: &str, kind: ProgressKind) -> ProgressEvent {
        ProgressEvent {
            server: server.into(),
            token: token.into(),
            kind,
        }
    }

    fn begin(title: &str) -> ProgressKind {
        ProgressKind::Begin {
            title: title.into(),
            message: None,
            percentage: Some(0),
        }
    }

    #[test]
    fn work_runs_shows_its_progress_then_lingers_once_done() {
        let t0 = Instant::now();
        let mut tracker = ProgressTracker::new(LINGER, t0);
        assert_eq!(tracker.snapshot(t0), None);
        assert_eq!(tracker.next_change(t0), None, "idle: nothing to wake for");

        tracker.apply(event("rust_analyzer", "check", begin("cargo clippy")), t0);
        tracker.apply(
            event(
                "rust_analyzer",
                "check",
                ProgressKind::Report {
                    message: Some("3/12: ruvi-core".into()),
                    percentage: Some(25),
                },
            ),
            t0,
        );
        let snap = tracker.snapshot(t0).unwrap();
        assert_eq!(snap.groups.len(), 1);
        assert_eq!(snap.groups[0].name, "rust_analyzer");
        assert_eq!(
            snap.groups[0].items,
            vec![ProgressItem {
                title: "cargo clippy".into(),
                message: "3/12: ruvi-core (25%)".into(),
                done: false,
            }]
        );
        // The spinner moves while the work runs.
        assert_eq!(tracker.next_change(t0), Some(t0 + SPINNER_FRAME));
        assert_eq!(tracker.snapshot(t0 + SPINNER_FRAME * 3).unwrap().frame, 3);

        let t1 = t0 + Duration::from_secs(1);
        tracker.apply(
            event(
                "rust_analyzer",
                "check",
                ProgressKind::End { message: None },
            ),
            t1,
        );
        let snap = tracker.snapshot(t1).unwrap();
        assert!(snap.groups[0].done());
        assert_eq!(snap.groups[0].items[0].message, "Completed");
        assert_eq!(tracker.next_change(t1), Some(t1 + LINGER));
        assert!(!tracker.expire((t1 + LINGER).checked_sub(Duration::from_millis(1)).unwrap()));
        assert!(tracker.expire(t1 + LINGER));
        assert_eq!(tracker.snapshot(t1 + LINGER), None);
    }

    #[test]
    fn servers_get_their_own_group_and_unknown_tokens_are_ignored() {
        let t0 = Instant::now();
        let mut tracker = ProgressTracker::new(LINGER, t0);
        tracker.apply(event("rust_analyzer", "a", begin("Indexing")), t0);
        tracker.apply(event("lua_ls", "a", begin("Loading")), t0);
        tracker.apply(event("rust_analyzer", "b", begin("cargo check")), t0);
        // Late reports and ends for work that never began show nothing.
        tracker.apply(event("taplo", "x", ProgressKind::End { message: None }), t0);
        let snap = tracker.snapshot(t0).unwrap();
        let names: Vec<_> = snap.groups.iter().map(|g| g.name.as_str()).collect();
        assert_eq!(names, ["rust_analyzer", "lua_ls"]);
        assert_eq!(snap.groups[0].items.len(), 2);
        assert_eq!(snap.groups[0].items[0].message, "In progress... (0%)");
    }

    #[test]
    fn work_that_never_ends_cannot_pile_up() {
        let t0 = Instant::now();
        let mut tracker = ProgressTracker::new(LINGER, t0);
        for n in 0..MAX_ITEMS + 5 {
            tracker.apply(event("s", &n.to_string(), begin(&n.to_string())), t0);
        }
        let items = &tracker.snapshot(t0).unwrap().groups[0].items;
        assert_eq!(items.len(), MAX_ITEMS);
        assert_eq!(items[0].title, "5", "the oldest work was dropped");
    }

    #[test]
    fn overlay_aggregates_lsp_and_packages_and_expires_after_linger() {
        let t0 = Instant::now();
        let mut overlay = ProgressOverlay::new(LINGER, t0);
        let mut editor = EditorState::new();
        assert!(!overlay.update(&mut editor, t0));
        assert_eq!(overlay.deadline(t0), None);

        overlay.apply(event("rust_analyzer", "idx", begin("Indexing")), t0);
        overlay.apply(
            event(
                "packages",
                "sync",
                ProgressKind::Begin {
                    title: "sync".into(),
                    message: Some("installing grammar rust".into()),
                    percentage: None,
                },
            ),
            t0,
        );
        assert!(overlay.update(&mut editor, t0));
        let snap = overlay.shown.as_ref().expect("progress snapshot");
        let names: Vec<_> = snap.groups.iter().map(|g| g.name.as_str()).collect();
        assert_eq!(names, ["rust_analyzer", "packages"]);
        assert_eq!(overlay.deadline(t0), Some(t0 + SPINNER_FRAME));

        let t1 = t0 + Duration::from_secs(1);
        overlay.apply(
            event("rust_analyzer", "idx", ProgressKind::End { message: None }),
            t1,
        );
        overlay.apply(
            event("packages", "sync", ProgressKind::End { message: None }),
            t1,
        );
        assert!(overlay.update(&mut editor, t1));
        assert_eq!(overlay.deadline(t1), Some(t1 + LINGER));

        assert!(overlay.update(&mut editor, t1 + LINGER));
        assert_eq!(overlay.shown, None);
        assert_eq!(overlay.deadline(t1 + LINGER), None);
    }
}
