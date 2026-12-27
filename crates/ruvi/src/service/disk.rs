//! Work on a project's disk, which can be one of the network and hang.

use std::sync::{Arc, Mutex, PoisonError, Weak, mpsc};
use std::time::Duration;

/// How long the disk may take.
const LIMIT: Duration = Duration::from_secs(10);
/// The most threads that were given up and still wait for a disk.
const MAX_STUCK: usize = 16;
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
    /// Those that were given up. One that ends takes its mark with it.
    static STUCK: Mutex<Vec<Weak<()>>> = Mutex::new(Vec::new());

    let stuck = || STUCK.lock().unwrap_or_else(PoisonError::into_inner);
    {
        let mut stuck = stuck();
        stuck.retain(|mark| mark.strong_count() > 0);
        if stuck.len() >= MAX_STUCK {
            return Err(HANGS.to_owned());
        }
    }
    let (done, result) = mpsc::channel();
    let runs = Arc::new(());
    let mark = Arc::downgrade(&runs);
    let thread = std::thread::Builder::new().name("ruvi-service-disk".to_owned());
    let started = thread.spawn(move || {
        let _ = done.send(work());
        drop(runs);
    });
    started.map_err(|err| err.to_string())?;
    result.recv_timeout(limit).unwrap_or_else(|_| {
        stuck().push(mark);
        Err(HANGS.to_owned())
    })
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

    /// Why: Ruvi can open many projects at once, and none of them hangs.
    #[test]
    fn work_that_goes_on_takes_nobodys_place() {
        let all = Arc::new(std::sync::Barrier::new(MAX_STUCK + 1));
        let at_once: Vec<_> = (0..=MAX_STUCK)
            .map(|_| {
                let all = Arc::clone(&all);
                std::thread::spawn(|| {
                    with_disk(move || {
                        all.wait();
                        Ok(())
                    })
                })
            })
            .collect();
        for one in at_once {
            assert_eq!(one.join().unwrap(), Ok(()));
        }
    }
}
