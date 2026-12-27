//! Work on a project's disk, which can be one of the network and hang.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::Duration;

/// How long the disk may take.
const LIMIT: Duration = Duration::from_secs(10);
/// The most threads that wait for a disk, those given up included.
const MAX_WAITING: usize = 16;
const HANGS: &str = "the disk of the project or of your home folder doesn't answer";

/// Does `work` on a thread that is given up when it takes too long.
///
/// # Errors
/// What `work` says, or that the disk hangs.
pub(crate) fn with_disk<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    within(LIMIT, work)
}

fn within<T: Send + 'static>(
    limit: Duration,
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    static WAITING: AtomicUsize = AtomicUsize::new(0);
    struct Waits;
    impl Drop for Waits {
        fn drop(&mut self) {
            WAITING.fetch_sub(1, Ordering::Relaxed);
        }
    }

    let before = WAITING.fetch_add(1, Ordering::Relaxed);
    let waits = Waits;
    if before >= MAX_WAITING {
        return Err(HANGS.to_owned());
    }
    let (done, result) = mpsc::channel();
    let thread = std::thread::Builder::new().name("ruvi-service-disk".to_owned());
    let started = thread.spawn(move || {
        let _waits = waits;
        let _ = done.send(work());
    });
    started.map_err(|err| err.to_string())?;
    result
        .recv_timeout(limit)
        .unwrap_or_else(|_| Err(HANGS.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Why: a folder on a network that is gone must fail its own start only.
    #[test]
    fn work_that_hangs_is_given_up() {
        let (_never, hangs) = mpsc::channel::<()>();
        let work = move || Ok(hangs.recv().is_ok());
        let said = within(Duration::from_millis(20), work).unwrap_err();
        assert_eq!(said, HANGS);
        assert_eq!(with_disk(|| Ok(7)), Ok(7));
        assert_eq!(
            with_disk(|| Err::<(), _>("no".to_owned())),
            Err("no".to_owned())
        );
    }
}
