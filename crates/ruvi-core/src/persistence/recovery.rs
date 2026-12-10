//! Centralized crash-recovery snapshots (`<recovery_dir>/<path_hash>.swp`).

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::buffer::Buffer;
use crate::coords::CharIdx;

use super::{
    PersistenceError, decode_standard_framed, encode_framed, path_hash_hex, write_secure_atomic,
};

/// 8-byte magic header identifying Ruvi crash-recovery snapshots.
pub const RECOVERY_MAGIC: [u8; 8] = *b"RUVIREC1";

/// Current binary format version for Ruvi crash-recovery snapshots.
pub const RECOVERY_FORMAT_VERSION: u32 = 1;

/// Maximum permitted uncompressed payload size for a recovery snapshot (`64 MiB`).
pub const MAX_RECOVERY_UNCOMPRESSED_BYTES: usize = 64 * 1024 * 1024;

/// Persisted crash-recovery record for an open buffer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecoveryRecord {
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
    /// Full UTF-8 buffer contents at snapshot time.
    pub content: String,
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
        if let Ok(env_host) =
            std::env::var("COMPUTERNAME").or_else(|_| std::env::var("HOSTNAME"))
        {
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

/// Returns the centralized recovery path `<recovery_dir>/<path_hash_hex(target_path)>.swp`.
#[must_use]
pub fn recovery_file_path(recovery_dir: &Path, target_path: &Path) -> PathBuf {
    recovery_dir.join(format!("{}.swp", path_hash_hex(target_path)))
}

/// Atomically writes a compressed recovery snapshot into `recovery_dir` (`0o600` on Unix).
pub fn write_recovery_snapshot(
    recovery_dir: &Path,
    target_path: &Path,
    buffer: &Buffer,
    base_sha256: [u8; 32],
    cursor: CharIdx,
) -> Result<PathBuf, PersistenceError> {
    let timestamp_unix_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());

    let record = RecoveryRecord {
        target_path: target_path.to_path_buf(),
        pid: std::process::id(),
        hostname: current_hostname(),
        timestamp_unix_secs,
        base_sha256,
        modified: buffer.is_dirty(),
        content: buffer.rope().to_string(),
        cursor_char: cursor.0,
    };

    write_recovery_record(recovery_dir, target_path, &record)
}

/// Atomically writes an explicit [`RecoveryRecord`] into `recovery_dir` (`0o600` on Unix).
pub fn write_recovery_record(
    recovery_dir: &Path,
    target_path: &Path,
    record: &RecoveryRecord,
) -> Result<PathBuf, PersistenceError> {
    let encoded = encode_framed(
        &RECOVERY_MAGIC,
        RECOVERY_FORMAT_VERSION,
        MAX_RECOVERY_UNCOMPRESSED_BYTES,
        &[],
        record,
    )?;

    let out_path = recovery_file_path(recovery_dir, target_path);
    write_secure_atomic(&out_path, &encoded)?;
    Ok(out_path)
}

fn read_recovery_file(path: &Path) -> Result<(RecoveryRecord, RecoveryLiveness), PersistenceError> {
    let bytes = fs::read(path)?;
    let record: RecoveryRecord = decode_standard_framed(
        &bytes,
        &RECOVERY_MAGIC,
        RECOVERY_FORMAT_VERSION,
        MAX_RECOVERY_UNCOMPRESSED_BYTES,
    )?;
    let liveness = check_record_liveness(record.pid, &record.hostname);
    Ok((record, liveness))
}

/// Reads and decodes the recovery snapshot for `target_path`, returning `Ok(None)` if absent.
pub fn read_recovery_snapshot(
    recovery_dir: &Path,
    target_path: &Path,
) -> Result<Option<(RecoveryRecord, RecoveryLiveness)>, PersistenceError> {
    let path = recovery_file_path(recovery_dir, target_path);
    match read_recovery_file(&path) {
        Ok(res) => Ok(Some(res)),
        Err(PersistenceError::Io(err)) if err.kind() == ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    }
}

/// Removes the recovery snapshot for `target_path` if present.
pub fn remove_recovery_snapshot(
    recovery_dir: &Path,
    target_path: &Path,
) -> Result<(), PersistenceError> {
    let path = recovery_file_path(recovery_dir, target_path);
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(()),
        Err(err) => Err(PersistenceError::Io(err)),
    }
}

/// Lists all `.swp` recovery snapshots currently stored in `recovery_dir`.
pub fn list_recovery_snapshots(
    recovery_dir: &Path,
) -> Result<Vec<(PathBuf, RecoveryRecord, RecoveryLiveness)>, PersistenceError> {
    let entries = match fs::read_dir(recovery_dir) {
        Ok(rd) => rd,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(PersistenceError::Io(err)),
    };

    let mut out = Vec::new();
    for entry in entries {
        let entry = entry?;
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("swp") {
            continue;
        }
        let file_type = entry.file_type()?;
        if !file_type.is_file() {
            continue;
        }
        let (record, liveness) = read_recovery_file(&path)?;
        out.push((path, record, liveness));
    }

    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}
