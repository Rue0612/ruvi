//! Limits and timings of the plugin supervisor.
//!
//! Every value is a `[plugin_host]` option in `config.toml` (see
//! `:help plugin-supervisor`); the defaults live here, in one place.

use std::time::Duration;

use crate::plugin::DEFAULT_MAX_MESSAGE_LEN;

/// Default number of crashes inside [`RestartPolicy::window`] that a plugin
/// may have and still be restarted.
pub const DEFAULT_MAX_RESTARTS: u32 = 3;
/// Default length of the crash-counting window.
pub const DEFAULT_RESTART_WINDOW: Duration = Duration::from_secs(60);
/// Default wait after the first crash; doubles with every further crash.
pub const DEFAULT_BACKOFF_INITIAL: Duration = Duration::from_millis(500);
/// Default longest wait between a crash and the next start.
pub const DEFAULT_BACKOFF_MAX: Duration = Duration::from_secs(30);
/// Default time a plugin gets to answer `initialize`.
pub const DEFAULT_STARTUP_TIMEOUT: Duration = Duration::from_secs(10);
/// Default time a plugin gets to answer `shutdown` and exit.
pub const DEFAULT_SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(2);
/// Default time Ruvi waits for a plugin to answer a request (`command/run`).
pub const DEFAULT_REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// Default time Ruvi takes to answer a call that waits for the user or for a
/// long job (`ui/confirm`, `browser/open`, `packages/run`).
pub const DEFAULT_LONG_REQUEST_TIMEOUT: Duration = Duration::from_secs(10 * 60);

/// When a crashing plugin is restarted and when it is given up on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RestartPolicy {
    /// A plugin that crashes more than this many times inside `window` is
    /// quarantined: it is not started again until the user resets it.
    pub max_restarts: u32,
    /// Crashes older than this no longer count.
    pub window: Duration,
    /// Wait after the first crash.
    pub backoff_initial: Duration,
    /// The wait doubles with each crash in the window, up to this.
    pub backoff_max: Duration,
}

impl Default for RestartPolicy {
    fn default() -> Self {
        Self {
            max_restarts: DEFAULT_MAX_RESTARTS,
            window: DEFAULT_RESTART_WINDOW,
            backoff_initial: DEFAULT_BACKOFF_INITIAL,
            backoff_max: DEFAULT_BACKOFF_MAX,
        }
    }
}

/// Everything the supervisor can be tuned with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HostOptions {
    /// Crash handling.
    pub restart: RestartPolicy,
    /// Time allowed for the `initialize` handshake.
    pub startup_timeout: Duration,
    /// Time allowed for `shutdown` before the process is killed.
    pub shutdown_timeout: Duration,
    /// Time allowed for a plugin to answer a request from Ruvi.
    pub request_timeout: Duration,
    /// Time Ruvi has to answer a call that waits for the user or runs long
    /// (`ui/confirm`, `browser/open`, `packages/run`).
    pub long_request_timeout: Duration,
    /// Largest message accepted from a plugin, in bytes.
    pub max_message_len: usize,
}

impl Default for HostOptions {
    fn default() -> Self {
        Self {
            restart: RestartPolicy::default(),
            startup_timeout: DEFAULT_STARTUP_TIMEOUT,
            shutdown_timeout: DEFAULT_SHUTDOWN_TIMEOUT,
            request_timeout: DEFAULT_REQUEST_TIMEOUT,
            long_request_timeout: DEFAULT_LONG_REQUEST_TIMEOUT,
            max_message_len: DEFAULT_MAX_MESSAGE_LEN,
        }
    }
}
