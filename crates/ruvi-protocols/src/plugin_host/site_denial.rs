//! Rate-limited, deduplicated user notices for blocked plugin sites.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use ruvi_core::site::Site;

use super::supervisor::Out;
use crate::site_filter::OnDenied;

/// Minimum time between repeated TUI notices for the same `(plugin, host)`.
const COOLDOWN: Duration = Duration::from_secs(30);
/// Cap on tracked distinct hosts per plugin so a retry storm with random
/// hostnames cannot grow memory or flood `:messages`.
const MAX_TRACKED_HOSTS: usize = 256;

/// Tracks recently reported blocked hosts for one plugin.
#[derive(Clone, Default)]
pub(super) struct DenialLimiter {
    recent: Arc<Mutex<HashMap<String, Instant>>>,
}

impl DenialLimiter {
    /// Returns `true` when `host` should be reported now, recording `now`.
    pub(super) fn should_notify(&self, host: &str, now: Instant) -> bool {
        let mut recent = self.recent.lock().unwrap_or_else(PoisonError::into_inner);
        if recent
            .get(host)
            .is_some_and(|prev| now.saturating_duration_since(*prev) < COOLDOWN)
        {
            return false;
        }
        if recent.len() >= MAX_TRACKED_HOSTS {
            recent.retain(|_, prev| now.saturating_duration_since(*prev) < COOLDOWN);
            if recent.len() >= MAX_TRACKED_HOSTS {
                return false;
            }
        }
        recent.insert(host.to_owned(), now);
        true
    }

    /// Builds an [`OnDenied`] callback that emits a rate-limited
    /// [`super::supervisor::HostEvent::Notice`] for `plugin`.
    pub(super) fn callback(&self, plugin: String, out: Out) -> OnDenied {
        let limiter = self.clone();
        Arc::new(move |host| {
            if limiter.should_notify(host, Instant::now()) {
                out.notice(&plugin, blocked_host_notice(&plugin, host));
            }
        })
    }
}

/// Formats the TUI notice for a runtime site denial.
pub(super) fn blocked_host_notice(plugin: &str, host: &str) -> String {
    if host.parse::<Site>().is_ok() {
        format!(
            "Plugin {plugin} was blocked from reaching {host} \
             (add \"{host}\" to sites in [plugin.{plugin}] in config.toml)"
        )
    } else {
        format!("Plugin {plugin} was blocked from reaching {host}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deduplicates_within_cooldown_and_reallows_after() {
        let limiter = DenialLimiter::default();
        let t0 = Instant::now();
        assert!(limiter.should_notify("evil.example.com", t0));
        assert!(!limiter.should_notify("evil.example.com", t0 + Duration::from_secs(1)));
        assert!(limiter.should_notify("other.example.com", t0 + Duration::from_secs(1)));
        assert!(limiter.should_notify("evil.example.com", t0 + COOLDOWN));
    }

    #[test]
    fn notice_includes_config_hint_only_for_valid_sites() {
        let valid = blocked_host_notice("demo", "api.example.com");
        assert!(valid.contains("Plugin demo"), "{valid}");
        assert!(valid.contains("api.example.com"), "{valid}");
        assert!(valid.contains("[plugin.demo]"), "{valid}");

        let port = blocked_host_notice("demo", "api.example.com:80");
        assert!(port.contains("api.example.com:80"), "{port}");
        assert!(!port.contains("[plugin.demo]"), "{port}");
    }
}
