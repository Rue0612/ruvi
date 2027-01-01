//! How Ruvi ends: when the user quits, when the terminal closes, and when the
//! system asks it to (decision 0135).

use std::sync::mpsc::SyncSender;

use ruvi_core::editor::EditorState;
use ruvi_modal::ModalEngine;

use super::buffers::persist_state_on_exit;
use crate::{AppEvent, RuntimeServices, RuviConfig};

/// Exit code after a request to end, as Neovim's.
const EXIT_CODE: i32 = 1;

/// Sends [`AppEvent::End`] when the terminal closes or the system asks Ruvi
/// to end.
#[cfg(unix)]
pub(crate) fn watch(events: SyncSender<AppEvent>) {
    if let Err(err) = unix::watch(events) {
        log::warn!("cannot tell when the terminal closes: {err}");
    }
}

#[cfg(not(unix))]
pub(crate) fn watch(_events: SyncSender<AppEvent>) {}

/// Keeps the unsaved text and closes what Ruvi started. Returns the exit code.
pub(crate) fn finish(
    editor: &EditorState,
    modal: &ModalEngine,
    config: &RuviConfig,
    services: &mut RuntimeServices,
) -> i32 {
    services.recovery.write_now(editor, config.swapfile);
    shut_down(editor, modal, services, config);
    EXIT_CODE
}

/// Saves Ruvi's own state and stops the language servers and plugins.
pub(super) fn shut_down(
    editor: &EditorState,
    modal: &ModalEngine,
    services: &mut RuntimeServices,
    config: &RuviConfig,
) {
    persist_state_on_exit(editor, modal, services, config);
    if let Some(lsp) = services.lsp.take() {
        lsp.shutdown();
    }
    if let Some(mut externals) = services.externals.take() {
        externals.shutdown();
    }
}

#[cfg(unix)]
mod unix {
    use std::io::{self, Read};
    use std::os::unix::net::UnixStream;
    use std::sync::mpsc::{SyncSender, TrySendError};
    use std::time::{Duration, Instant};

    use signal_hook::consts::{SIGHUP, SIGTERM};
    use signal_hook::low_level::{emulate_default_handler, pipe};

    use crate::AppEvent;

    /// How long Ruvi has to end by itself. After it, the signal ends Ruvi, so
    /// one that hangs never stays behind without a terminal.
    const TIME_TO_END: Duration = Duration::from_secs(10);
    /// Time between two tries to leave the request in a full queue.
    const RETRY_DELAY: Duration = Duration::from_millis(20);

    pub(super) fn watch(events: SyncSender<AppEvent>) -> io::Result<()> {
        let (mut requests, signalled) = UnixStream::pair()?;
        std::thread::Builder::new()
            .name("ruvi-end-request".to_owned())
            .spawn(move || {
                if requests.read_exact(&mut [0]).is_ok() {
                    request_end(&events);
                }
            })?;
        for signal in [SIGHUP, SIGTERM] {
            pipe::register(signal, signalled.try_clone()?)?;
        }
        Ok(())
    }

    fn request_end(events: &SyncSender<AppEvent>) {
        let deadline = Instant::now() + TIME_TO_END;
        while Instant::now() < deadline
            && matches!(events.try_send(AppEvent::End), Err(TrySendError::Full(_)))
        {
            std::thread::sleep(RETRY_DELAY);
        }
        std::thread::sleep(deadline.saturating_duration_since(Instant::now()));
        let _ = emulate_default_handler(SIGTERM);
    }
}

/// Ends the programs that still run, and deletes what they worked on.
pub(crate) fn leave_nothing() {
    ruvi_core::timed::end_all();
    ruvi_core::pull_request::discard_all();
}
