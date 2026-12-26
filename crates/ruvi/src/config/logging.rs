//! `tracing` log file initialization and `RUVI_LOG` directive parsing.

use std::fs::{self, OpenOptions};
use std::path::Path;
use std::sync::Mutex;

use tracing_subscriber::filter::{LevelFilter, Targets};
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

use super::{ConfigError, ensure_secure_dir};

/// Initializes `tracing` logging to a specific `log_path` (`0o700` dir, `0o600` file).
///
/// Controlled by `RUVI_LOG` (defaulting to `warn`). Safe to call repeatedly: if a global
/// subscriber is already installed, returns `Ok(())`.
pub fn init_tracing_to_path(log_path: &Path) -> Result<(), ConfigError> {
    if let Some(parent) = log_path.parent()
        && !parent.as_os_str().is_empty()
    {
        ensure_secure_dir(parent)?;
    }

    let mut opts = OpenOptions::new();
    opts.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let file = opts.open(log_path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(fs::Permissions::from_mode(0o600))?;
    }

    let filter = std::env::var("RUVI_LOG")
        .map_or_else(|_| default_log_targets(), |spec| parse_log_targets(&spec));

    let _ = tracing_subscriber::registry()
        .with(
            tracing_subscriber::fmt::layer()
                .with_writer(Mutex::new(file))
                .with_ansi(false),
        )
        .with(filter)
        .try_init();

    Ok(())
}

/// Default `tracing` filter used when `RUVI_LOG` is unset or invalid.
fn default_log_targets() -> Targets {
    Targets::new().with_default(LevelFilter::WARN)
}

/// Parses a `RUVI_LOG` directive string (e.g. `debug` or `ruvi::lsp=debug,warn`)
/// into [`Targets`], falling back to `warn` on empty or invalid input.
pub(crate) fn parse_log_targets(spec: &str) -> Targets {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return default_log_targets();
    }
    trimmed
        .parse::<Targets>()
        .unwrap_or_else(|_| default_log_targets())
}
