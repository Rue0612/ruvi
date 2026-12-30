//! When the thread that reads the terminal may read: one event for each
//! permit, so that keys typed for another program are left alone. A long `:`
//! command gives permits too, to see a `<C-c>` while the event loop waits.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, mpsc};

use ruvi_modal::InterruptSource;
use ruvi_tui::ui::{InputEvent, KeyCode, KeyEventKind, KeyModifiers};

/// Gives the reading thread its permits and remembers a `<C-c>`.
pub(crate) struct InputPermits {
    /// `None` once the thread has to end.
    sender: Mutex<Option<mpsc::SyncSender<()>>>,
    /// The thread waits for a permit.
    waiting: AtomicBool,
    interrupted: AtomicBool,
}

impl InputPermits {
    /// The permits, and where the reading thread waits for them.
    pub(crate) fn new() -> (Arc<Self>, mpsc::Receiver<()>) {
        let (sender, receiver) = mpsc::sync_channel(1);
        let permits = Self {
            sender: Mutex::new(Some(sender)),
            waiting: AtomicBool::new(true),
            interrupted: AtomicBool::new(false),
        };
        (Arc::new(permits), receiver)
    }

    /// Lets the thread read one event, unless it is about to already.
    pub(crate) fn grant(&self) {
        if self.waiting.swap(false, Ordering::SeqCst)
            && let Some(sender) = &*self.sender.lock().unwrap_or_else(PoisonError::into_inner)
        {
            let _ = sender.try_send(());
        }
    }

    /// The thread read `event`, and hands it to the event loop next.
    pub(crate) fn note_read(&self, event: &InputEvent) {
        if is_ctrl_c(event) {
            self.interrupted.store(true, Ordering::SeqCst);
        }
        self.waiting.store(true, Ordering::SeqCst);
    }

    /// Ends the thread at its next wait.
    pub(crate) fn close(&self) {
        *self.sender.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }
}

impl InterruptSource for InputPermits {
    fn reset(&self) {
        self.interrupted.store(false, Ordering::SeqCst);
    }

    fn interrupted(&self) -> bool {
        self.grant();
        self.interrupted.load(Ordering::SeqCst)
    }
}

fn is_ctrl_c(event: &InputEvent) -> bool {
    matches!(event, InputEvent::Key(key)
        if key.code == KeyCode::Char('c')
            && key.modifiers == KeyModifiers::CONTROL
            && key.kind != KeyEventKind::Release)
}

#[cfg(test)]
mod tests {
    use ruvi_tui::ui::KeyEvent;

    use super::*;

    fn key(ch: char, modifiers: KeyModifiers) -> InputEvent {
        InputEvent::Key(KeyEvent {
            code: KeyCode::Char(ch),
            modifiers,
            kind: KeyEventKind::Press,
        })
    }

    #[test]
    fn a_running_command_sees_a_ctrl_c_typed_after_other_keys() {
        let (permits, reader) = InputPermits::new();
        permits.reset();
        assert!(!permits.interrupted());
        reader.try_recv().expect("the thread may read");
        permits.note_read(&key('j', KeyModifiers::NONE));
        assert!(!permits.interrupted());
        reader.try_recv().expect("and read on after a key");
        permits.note_read(&key('c', KeyModifiers::CONTROL));
        assert!(permits.interrupted());
        permits.reset();
        assert!(!permits.interrupted());
    }

    #[test]
    fn asking_twice_lets_the_thread_read_once() {
        let (permits, reader) = InputPermits::new();
        permits.grant();
        reader.try_recv().expect("one permit");
        permits.grant();
        let _ = permits.interrupted();
        assert!(reader.try_recv().is_err(), "it is reading already");
    }

    #[test]
    fn closing_ends_the_wait() {
        let (permits, reader) = InputPermits::new();
        permits.close();
        assert_eq!(reader.recv(), Err(mpsc::RecvError));
    }
}
