//! Crash-recovery copies of unsaved changes, all in one private directory.
//!
//! A copy is `<recovery_dir>/<path_hash>.<session>.swp`. The name is unique, so
//! a session never replaces a copy left by a crash or by another Ruvi that has
//! the same file open.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use ropey::Rope;
use serde::{Deserialize, Serialize, Serializer};

use super::limits::{Limits, read_saved};
use super::{
    PersistenceError, decode_standard_framed, encode_framed, path_hash_hex, write_secure_atomic,
};

/// 8-byte magic header identifying Ruvi crash-recovery snapshots.
pub const RECOVERY_MAGIC: [u8; 8] = *b"RUVIREC1";

/// Current binary format version for Ruvi crash-recovery snapshots.
pub const RECOVERY_FORMAT_VERSION: u32 = 1;

/// Maximum permitted uncompressed payload size for a recovery snapshot (`64 MiB`).
pub const MAX_RECOVERY_UNCOMPRESSED_BYTES: usize = 64 * 1024 * 1024;

/// What may be read from a recovery snapshot, which is nearly all text.
const LIMITS: Limits = Limits {
    payload: MAX_RECOVERY_UNCOMPRESSED_BYTES,
    structure: 1024,
};

/// Persisted crash-recovery record for an open buffer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecoveryRecord<T = String> {
    /// Original target file path (or logical identifier).
    pub target_path: PathBuf,
    /// Process ID that wrote the snapshot.
    pub pid: u32,
    /// Hostname of the machine that wrote the snapshot.
    pub hostname: String,
    /// Unix timestamp in seconds when the snapshot was written.
    pub timestamp_unix_secs: u64,
    /// SHA-256 digest of the buffer when loaded/saved cleanly.
    pub base_sha256: [u8; 32],
    /// Whether the buffer had unsaved edits when the snapshot was written.
    pub modified: bool,
    /// Full UTF-8 buffer contents at snapshot time. A copy is written from
    /// [`RopeText`] and read back as a `String`.
    pub content: T,
    /// Cursor position in buffer `char` coordinates.
    pub cursor_char: usize,
}

/// Process liveness classification for a [`RecoveryRecord`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecoveryLiveness {
    /// Snapshot belongs to a live local process (`pid`).
    LiveProcess(u32),
    /// Local process `pid` no longer exists (safe to offer recovery or clean up).
    Stale,
    /// Liveness cannot be determined (remote host, non-Unix platform, or invalid PID).
    Unknown,
}

/// Returns the current machine hostname using pure Rust without `unsafe`.
#[must_use]
pub fn current_hostname() -> String {
    #[cfg(unix)]
    {
        if let Ok(raw) = fs::read_to_string("/etc/hostname") {
            let trimmed = raw.trim();
            if !trimmed.is_empty() {
                return trimmed.to_owned();
            }
        }
        if let Ok(env_host) = std::env::var("HOSTNAME") {
            let trimmed = env_host.trim();
            if !trimmed.is_empty() {
                return trimmed.to_owned();
            }
        }
        "localhost".to_owned()
    }

    #[cfg(not(unix))]
    {
        if let Ok(env_host) = std::env::var("COMPUTERNAME").or_else(|_| std::env::var("HOSTNAME")) {
            let trimmed = env_host.trim();
            if !trimmed.is_empty() {
                return trimmed.to_owned();
            }
        }
        "localhost".to_owned()
    }
}

/// Evaluates whether the process identified by `(pid, hostname)` is still alive.
#[must_use]
pub fn check_record_liveness(pid: u32, hostname: &str) -> RecoveryLiveness {
    if hostname != current_hostname() {
        return RecoveryLiveness::Unknown;
    }

    #[cfg(unix)]
    {
        let Some(rustix_pid) = i32::try_from(pid)
            .ok()
            .and_then(rustix::process::Pid::from_raw)
        else {
            return RecoveryLiveness::Unknown;
        };

        match rustix::process::test_kill_process(rustix_pid) {
            // After a restart, another program may have the same number.
            Ok(()) | Err(rustix::io::Errno::PERM) if is_other_program(pid) => {
                RecoveryLiveness::Stale
            }
            Ok(()) | Err(rustix::io::Errno::PERM) => RecoveryLiveness::LiveProcess(pid),
            Err(rustix::io::Errno::SRCH) => RecoveryLiveness::Stale,
            Err(_) => RecoveryLiveness::Unknown,
        }
    }

    #[cfg(not(unix))]
    {
        if pid == std::process::id() {
            RecoveryLiveness::LiveProcess(pid)
        } else {
            RecoveryLiveness::Unknown
        }
    }
}

/// Whether process `pid` is known to run a program other than this one. Only
/// Linux tells, through `/proc`.
#[cfg(unix)]
fn is_other_program(pid: u32) -> bool {
    let name = |process: &str| fs::read_to_string(format!("/proc/{process}/comm"));
    match (name(&pid.to_string()), name("self")) {
        (Ok(theirs), Ok(ours)) => theirs != ours,
        _ => false,
    }
}

/// Extension of a recovery copy.
const RECOVERY_EXTENSION: &str = "swp";

/// Returns a new, unique path in `recovery_dir` for a copy of `target_path`.
#[must_use]
pub fn new_recovery_path(recovery_dir: &Path, target_path: &Path) -> PathBuf {
    let hash = path_hash_hex(target_path);
    let nanos = since_epoch().as_nanos();
    let pid = std::process::id();
    recovery_dir.join(format!("{hash}.{pid}-{nanos}.{RECOVERY_EXTENSION}"))
}

/// The current time as [`RecoveryRecord::timestamp_unix_secs`] stores it.
#[must_use]
pub fn unix_now_secs() -> u64 {
    since_epoch().as_secs()
}

fn since_epoch() -> Duration {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
}

/// The text of a [`Rope`], saved as a `String` is but without first copying it
/// into one.
#[derive(Clone, Debug)]
pub struct RopeText(pub Rope);

impl Serialize for RopeText {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(&self.0)
    }
}

/// Atomically writes `record` to `copy_path` (`0o600` on Unix).
pub fn write_recovery_record<T: Serialize>(
    copy_path: &Path,
    record: &RecoveryRecord<T>,
) -> Result<(), PersistenceError> {
    let encoded = encode_framed(
        &RECOVERY_MAGIC,
        RECOVERY_FORMAT_VERSION,
        MAX_RECOVERY_UNCOMPRESSED_BYTES,
        &[],
        record,
    )?;
    write_secure_atomic(copy_path, &encoded)?;
    Ok(())
}

/// Reads the recovery copy at `copy_path` and whether its writer still runs.
pub fn read_recovery_record(
    copy_path: &Path,
) -> Result<(RecoveryRecord, RecoveryLiveness), PersistenceError> {
    let bytes = read_saved(copy_path, LIMITS)?;
    let record: RecoveryRecord =
        decode_standard_framed(&bytes, &RECOVERY_MAGIC, RECOVERY_FORMAT_VERSION, LIMITS)?;
    let liveness = check_record_liveness(record.pid, &record.hostname);
    Ok((record, liveness))
}

/// Paths of every recovery copy of `target_path`, in no particular order.
pub fn recovery_copies_of(
    recovery_dir: &Path,
    target_path: &Path,
) -> Result<Vec<PathBuf>, PersistenceError> {
    let entries = match fs::read_dir(recovery_dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(PersistenceError::Io(err)),
    };
    let prefix = format!("{}.", path_hash_hex(target_path));
    let mut copies = Vec::new();
    for entry in entries {
        let entry = entry?;
        let path = entry.path();
        let ours = entry
            .file_name()
            .to_str()
            .is_some_and(|name| name.starts_with(&prefix))
            && path
                .extension()
                .is_some_and(|ext| ext == RECOVERY_EXTENSION);
        if ours && entry.file_type()?.is_file() {
            copies.push(path);
        }
    }
    Ok(copies)
}

/// Removes the recovery copy at `copy_path` if present.
pub fn remove_recovery_copy(copy_path: &Path) -> Result<(), PersistenceError> {
    match fs::remove_file(copy_path) {
        Err(err) if err.kind() != ErrorKind::NotFound => Err(PersistenceError::Io(err)),
        _ => Ok(()),
    }
}
