//! Work on a thread that starts with the first job. Only the job asked for
//! last matters: a new one takes the place of the one that waits, and stops
//! the one that is being done.
//!
//! A read that the system holds, such as on a network folder that is gone,
//! can't be stopped. It holds this thread only: the next jobs wait, and
//! leaving Ruvi doesn't wait for it.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;

struct Desk<J, A> {
    job: Option<(u64, J)>,
    answer: Option<(u64, A)>,
    busy: bool,
    closed: bool,
}

struct Shared<J, A> {
    desk: Mutex<Desk<J, A>>,
    changed: Condvar,
    /// Number of the job asked for last.
    latest: AtomicU64,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl<J, A> Shared<J, A> {
    fn desk(&self) -> MutexGuard<'_, Desk<J, A>> {
        self.desk.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn sleep<'a>(&self, desk: MutexGuard<'a, Desk<J, A>>) -> MutexGuard<'a, Desk<J, A>> {
        let woken = self.changed.wait(desk);
        woken.unwrap_or_else(PoisonError::into_inner)
    }

    fn is_latest(&self, number: u64) -> bool {
        self.latest.load(Ordering::Acquire) == number
    }
}

/// Does a job, or gives `None` once it is no longer wanted, which the second
/// argument says.
type Work<J, A> = fn(&J, &dyn Fn() -> bool) -> Option<A>;

pub(crate) struct LatestJob<J, A> {
    shared: Arc<Shared<J, A>>,
    name: &'static str,
    work: Work<J, A>,
    started: bool,
}

impl<J: Send + 'static, A: Send + 'static> LatestJob<J, A> {
    /// Jobs done by `work` on a thread called `name`. `wake` runs on that
    /// thread when there is an answer to [`take`](Self::take).
    pub(crate) fn new(
        name: &'static str,
        work: Work<J, A>,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        let desk = Desk {
            job: None,
            answer: None,
            busy: false,
            closed: false,
        };
        let shared = Shared {
            desk: Mutex::new(desk),
            changed: Condvar::new(),
            latest: AtomicU64::new(0),
            wake,
        };
        Self {
            shared: Arc::new(shared),
            name,
            work,
            started: false,
        }
    }

    /// Does `job` next, instead of any other.
    pub(crate) fn ask(&mut self, job: J) {
        let number = self.shared.latest.fetch_add(1, Ordering::AcqRel) + 1;
        {
            let mut desk = self.shared.desk();
            desk.job = Some((number, job));
            desk.answer = None;
        }
        self.shared.changed.notify_all();
        if !self.started {
            self.start();
        }
    }

    fn start(&mut self) {
        let shared = Arc::clone(&self.shared);
        let work = self.work;
        let thread = thread::Builder::new().name(self.name.to_owned());
        // Without a thread the answer is late, and the next job tries again.
        self.started = thread.spawn(move || run(&shared, work)).is_ok();
    }

    /// Answers nothing until [`Self::let_go`], as if the system held each
    /// job.
    #[cfg(test)]
    pub(crate) fn held(mut self) -> Self {
        self.started = true;
        self
    }

    #[cfg(test)]
    pub(crate) fn let_go(&mut self) {
        self.start();
    }

    /// Does nothing until the next [`Self::ask`].
    pub(crate) fn cancel(&self) {
        self.shared.latest.fetch_add(1, Ordering::AcqRel);
        let mut desk = self.shared.desk();
        desk.job = None;
        desk.answer = None;
    }

    /// The answer to the last [`Self::ask`], once.
    pub(crate) fn take(&self) -> Option<A> {
        let (number, answer) = self.shared.desk().answer.take()?;
        self.shared.is_latest(number).then_some(answer)
    }

    #[cfg(test)]
    pub(crate) fn wait_idle(&self) {
        let mut desk = self.shared.desk();
        while desk.busy || desk.job.is_some() {
            desk = self.shared.sleep(desk);
        }
    }
}

impl<J, A> std::fmt::Debug for LatestJob<J, A> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let name = self.name;
        f.debug_struct("LatestJob")
            .field("name", &name)
            .finish_non_exhaustive()
    }
}

impl<J, A> Drop for LatestJob<J, A> {
    fn drop(&mut self) {
        self.shared.latest.fetch_add(1, Ordering::AcqRel);
        self.shared.desk().closed = true;
        self.shared.changed.notify_all();
    }
}

fn run<J, A>(shared: &Shared<J, A>, work: Work<J, A>) {
    let mut desk = shared.desk();
    while !desk.closed {
        let Some((number, job)) = desk.job.take() else {
            desk = shared.sleep(desk);
            continue;
        };
        desk.busy = true;
        drop(desk);
        let answer = work(&job, &|| shared.is_latest(number));
        desk = shared.desk();
        if let Some(answer) = answer.filter(|_| shared.is_latest(number)) {
            desk.answer = Some((number, answer));
            drop(desk);
            (shared.wake)();
            desk = shared.desk();
        }
        desk.busy = false;
        shared.changed.notify_all();
    }
}
