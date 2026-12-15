#![forbid(unsafe_code)]
//! Cold-start latency verification for `--release` `ruvi` binary (< 15 ms to Frame 1).

#[cfg(unix)]
use std::path::{Path, PathBuf};
#[cfg(unix)]
use std::process::Command;

#[cfg(unix)]
use tempfile::tempdir;

/// Set by CI after the release build: a missing binary then fails the test.
#[cfg(unix)]
const GATE_ENV: &str = "RUVI_REQUIRE_COLD_START";

#[cfg(unix)]
fn find_release_binary() -> Option<PathBuf> {
    if let Some(target_dir) = std::env::var_os("CARGO_TARGET_DIR") {
        let candidate = PathBuf::from(target_dir).join("release").join("ruvi");
        if candidate.is_file() {
            return Some(candidate);
        }
    }

    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let workspace_root = manifest_dir.parent()?.parent()?;
    let candidate = workspace_root.join("target").join("release").join("ruvi");
    if candidate.is_file() {
        Some(candidate)
    } else {
        None
    }
}

/// The release binary, or `None` (the test then skips) outside the CI gate.
#[cfg(unix)]
fn release_binary_or_skip(test: &str) -> Option<PathBuf> {
    let found = find_release_binary();
    if found.is_none() {
        // The CI `build` job sets the gate variable after building the release
        // binary; a missing binary there means the gate silently stopped
        // running, which must fail the job.
        assert!(
            std::env::var_os(GATE_ENV).is_none(),
            "target/release/ruvi is missing: build it with `cargo build --release` first"
        );
        eprintln!(
            "skipping {test}: target/release/ruvi not built yet (run `cargo build --release`)"
        );
    }
    found
}

#[cfg(unix)]
#[test]
fn release_cold_start_to_frame1_under_15ms() {
    let Some(release_bin) = release_binary_or_skip("release_cold_start_to_frame1_under_15ms")
    else {
        return;
    };
    let xdg = tempdir().unwrap();
    let work = tempdir().unwrap();
    // Plain text on purpose: a source file would trigger the LSP trust prompt
    // when a server such as rust-analyzer is on PATH, and the prompt would eat
    // the `:q<CR>` that ends each run.
    let sample = work.path().join("bench.txt");
    std::fs::write(&sample, "fn main() {\n    println!(\"hello\");\n}\n").unwrap();
    assert_median_under_budget(&release_bin, xdg.path(), Some(&sample));
}

/// Without a file Ruvi shows the home screen. With no `config.toml` the
/// shipped config applies, which names `ruvi-home` as the home plugin, and
/// Frame 1 must still not wait for that plugin (or for its install).
#[cfg(unix)]
#[test]
fn release_cold_start_without_a_file_still_draws_frame1_under_15ms() {
    let Some(release_bin) =
        release_binary_or_skip("release_cold_start_without_a_file_still_draws_frame1_under_15ms")
    else {
        return;
    };
    let xdg = tempdir().unwrap();
    assert_median_under_budget(&release_bin, xdg.path(), None);
}

/// Starts `release_bin` five times in a pty (opening `file`, or no file) and
/// asserts that the median time to the end of Frame 1 is under 15 ms.
#[cfg(unix)]
fn assert_median_under_budget(release_bin: &Path, xdg: &Path, file: Option<&Path>) {
    let script = r#"
import fcntl, os, pty, select, struct, subprocess, sys, termios, time

bin_path = sys.argv[1]
file_args = sys.argv[2:]

durations_ms = []
for _ in range(5):
    master, slave = pty.openpty()
    fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 24, 80, 0, 0))

    def setup_ctty():
        os.setsid()
        fcntl.ioctl(slave, termios.TIOCSCTTY, 0)

    t0 = time.perf_counter_ns()
    proc = subprocess.Popen(
        [bin_path, *file_args],
        stdin=slave,
        stdout=slave,
        stderr=slave,
        preexec_fn=setup_ctty,
        close_fds=True,
    )
    os.close(slave)

    buf = bytearray()
    deadline = time.monotonic() + 5.0
    frame1_ns = None
    while time.monotonic() < deadline:
        r, _, _ = select.select([master], [], [], 1.0)
        if not r:
            continue
        chunk = os.read(master, 65536)
        if not chunk:
            break
        buf.extend(chunk)
        if b"\x1b[?2026l" in buf:
            frame1_ns = time.perf_counter_ns()
            break

    assert frame1_ns is not None, f"never saw DEC 2026 Frame 1 end; got {bytes(buf)!r}"
    durations_ms.append((frame1_ns - t0) / 1_000_000.0)

    os.write(master, b":q\r")
    rc = proc.wait(timeout=5.0)
    assert rc == 0, f"expected clean exit 0, got {rc}"
    try:
        os.close(master)
    except OSError:
        pass

for ms in durations_ms:
    print(f"{ms:.3f}")
"#;

    let out = Command::new("python3")
        .arg("-c")
        .arg(script)
        .arg(release_bin)
        .args(file)
        .env("XDG_CONFIG_HOME", xdg.join("config"))
        .env("XDG_DATA_HOME", xdg.join("data"))
        .env("XDG_STATE_HOME", xdg.join("state"))
        .output()
        .expect("run python3 cold-start benchmark");

    assert!(
        out.status.success(),
        "cold-start harness failed ({}): stderr={}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );

    let stdout = String::from_utf8_lossy(&out.stdout);
    let mut times: Vec<f64> = stdout
        .lines()
        .map(|l| l.trim().parse::<f64>().expect("parse ms float"))
        .collect();
    assert_eq!(times.len(), 5);
    eprintln!(
        "release cold-start to Frame 1 (ms): {:?}",
        times
            .iter()
            .map(|t| format!("{t:.2}ms"))
            .collect::<Vec<_>>()
    );

    times.sort_by(f64::total_cmp);
    let median_ms = times[times.len() / 2];
    eprintln!("median cold-start to Frame 1: {median_ms:.2} ms (budget < 15.00 ms)");
    assert!(
        median_ms < 15.0,
        "median cold-start {median_ms:.2} ms exceeded 15 ms budget (samples: {times:?})"
    );
}
