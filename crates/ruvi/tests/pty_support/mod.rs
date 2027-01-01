//! Shared PTY integration-test driver and ANSI screen replay helpers.

use std::fs;
use std::path::Path;
use std::process::Command;

use serde::Serialize;

const RUVI_BIN: &str = env!("CARGO_BIN_EXE_ruvi");
const DRIVER_PY: &str = include_str!("driver.py");

/// Classic minimal v6 config preset for tests that pin screen columns and the
/// classic statusline without fold markers, which-key popups, or cmdline
/// completion overlays.
pub const CLASSIC_V6_CONFIG: &str = "\
config_version = 6
foldcolumn = false
which_key = false
[cmdline_completion]
enabled = false
[statusline]
style = \"classic\"
";

/// Shared v6 end-to-end config fixture with classic statusline and persistent
/// undo/cursor history enabled.
pub const E2E_V6_CONFIG: &str = include_str!("../e2e-config.toml");

/// A single scripted interaction executed by the Python PTY driver.
pub enum PtyStep<'a> {
    /// Wait for `wait` bytes (or `b"__IDLE__"` to drain until quiet), then write `send`.
    WaitAndSend { wait: &'a [u8], send: &'a [u8] },
    /// Sleep for the given duration in milliseconds, then drain briefly.
    SleepMs(u64),
    /// Write `content` to `path` with `fsync` to trigger file watchers.
    WriteFile { path: &'a Path, content: &'a str },
    /// Wait until a program that Ruvi runs wrote something to this file.
    WaitForFile(&'a Path),
    /// Give the terminal a new size.
    Resize { rows: u16, cols: u16 },
}

/// How the PTY driver settles between steps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettleMode {
    /// No extra drain or pause around writes.
    None,
    /// Sleep for the given milliseconds after writing step bytes.
    PostSendSleepMs(u64),
    /// Drain quiet output after matching a wait needle.
    DrainQuiet,
}

/// Configuration for a single `ruvi` PTY run.
pub struct PtyOptions<'a> {
    pub rows: u16,
    pub cols: u16,
    pub default_config: &'a str,
    pub stdin_pipe: Option<&'a [u8]>,
    pub settle: SettleMode,
}

/// Raw exit status and captured terminal stream from a PTY run.
pub struct PtyRunOutput {
    pub exit_code: i32,
    pub pty_bytes: Vec<u8>,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum WireStep<'a> {
    WaitSend { wait: String, send: String },
    Sleep { ms: u64 },
    WriteFile { path: &'a str, content: &'a str },
    WaitFile { path: &'a str },
    Resize { rows: u16, cols: u16 },
}

fn encode_steps_json(steps: &[PtyStep<'_>]) -> String {
    let wire: Vec<WireStep<'_>> = steps
        .iter()
        .map(|step| match *step {
            PtyStep::WaitAndSend { wait, send } => WireStep::WaitSend {
                wait: b64(wait),
                send: b64(send),
            },
            PtyStep::SleepMs(ms) => WireStep::Sleep { ms },
            PtyStep::WriteFile { path, content } => WireStep::WriteFile {
                path: path.to_str().expect("utf8 path"),
                content,
            },
            PtyStep::WaitForFile(path) => WireStep::WaitFile {
                path: path.to_str().expect("utf8 path"),
            },
            PtyStep::Resize { rows, cols } => WireStep::Resize { rows, cols },
        })
        .collect();
    serde_json::to_string(&wire).expect("serialize PTY steps")
}

/// Runs `ruvi` inside a real PTY with structured [`PtyStep`] actions.
pub fn run_pty_steps(
    args: &[&str],
    xdg_root: &Path,
    options: &PtyOptions<'_>,
    steps: &[PtyStep<'_>],
) -> PtyRunOutput {
    run_program_steps(RUVI_BIN, args, xdg_root, options, steps)
}

/// Like [`run_pty_steps`], for a test that starts Ruvi through another program.
pub fn run_program_steps(
    program: &str,
    args: &[&str],
    xdg_root: &Path,
    options: &PtyOptions<'_>,
    steps: &[PtyStep<'_>],
) -> PtyRunOutput {
    let config_home = xdg_root.join("config");
    let config_file = config_home.join("ruvi").join("config.toml");
    if !config_file.exists() {
        fs::create_dir_all(config_file.parent().unwrap()).unwrap();
        fs::write(&config_file, options.default_config).unwrap();
    }
    let data_home = xdg_root.join("data");
    let state_home = xdg_root.join("state");
    let steps_json = encode_steps_json(steps);

    let (drain_after_wait, post_send_sleep_ms) = match options.settle {
        SettleMode::None => ("0", 0),
        SettleMode::PostSendSleepMs(ms) => ("0", ms),
        SettleMode::DrainQuiet => ("1", 0),
    };

    let mut cmd = Command::new("python3");
    cmd.arg("-c")
        .arg(DRIVER_PY)
        .arg(program)
        .arg(options.rows.to_string())
        .arg(options.cols.to_string())
        .args(args)
        .env("XDG_CONFIG_HOME", &config_home)
        .env("XDG_DATA_HOME", &data_home)
        .env("XDG_STATE_HOME", &state_home)
        // A shell may export these; they would hide a terminal without a size.
        .env_remove("COLUMNS")
        .env_remove("LINES")
        .env("TEST_STEPS_JSON", &steps_json)
        .env("TEST_DRAIN_AFTER_WAIT", drain_after_wait)
        .env("TEST_POST_SEND_SLEEP_MS", post_send_sleep_ms.to_string());

    if let Some(bytes) = options.stdin_pipe {
        cmd.env("TEST_STDIN_B64", b64(bytes));
    } else {
        cmd.env_remove("TEST_STDIN_B64");
    }

    let output = cmd.output().expect("spawn python3 PTY harness");
    assert!(
        output.status.success(),
        "python3 PTY harness failed ({}): stderr={}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        output.stdout.len() >= 4,
        "harness returned truncated output"
    );
    let exit_code = i32::from_le_bytes(output.stdout[..4].try_into().unwrap());
    let pty_bytes = output.stdout[4..].to_vec();
    PtyRunOutput {
        exit_code,
        pty_bytes,
    }
}

/// Runs `ruvi` inside a real PTY with simple `(wait, send)` byte pairs.
pub fn run_pty_pairs(
    args: &[&str],
    xdg_root: &Path,
    options: &PtyOptions<'_>,
    steps: &[(&[u8], &[u8])],
) -> PtyRunOutput {
    let converted: Vec<PtyStep<'_>> = steps
        .iter()
        .map(|&(wait, send)| PtyStep::WaitAndSend { wait, send })
        .collect();
    run_pty_steps(args, xdg_root, options, &converted)
}

/// Runs `ruvi` in a PTY with the classic v6 preset and 50 ms post-send settle
/// pause, returning `(exit_code, screen_lines)`.
pub fn run_pty_screen(
    args: &[&str],
    xdg_root: &Path,
    rows: u16,
    cols: u16,
    steps: &[(&[u8], &[u8])],
) -> (i32, Vec<String>) {
    let options = PtyOptions {
        rows,
        cols,
        default_config: CLASSIC_V6_CONFIG,
        stdin_pipe: None,
        settle: SettleMode::PostSendSleepMs(50),
    };
    let output = run_pty_pairs(args, xdg_root, &options, steps);
    let lines = replay_ansi_screen(&output.pty_bytes, usize::from(rows), usize::from(cols));
    (output.exit_code, lines)
}

/// Minimal standard Base64 encoder for passing arbitrary bytes to Python.
#[must_use]
pub fn b64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = u32::from(*chunk.get(1).unwrap_or(&0));
        let b2 = u32::from(*chunk.get(2).unwrap_or(&0));
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(char::from(TABLE[((triple >> 18) & 0x3F) as usize]));
        out.push(char::from(TABLE[((triple >> 12) & 0x3F) as usize]));
        if chunk.len() > 1 {
            out.push(char::from(TABLE[((triple >> 6) & 0x3F) as usize]));
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(char::from(TABLE[(triple & 0x3F) as usize]));
        } else {
            out.push('=');
        }
    }
    out
}

/// Reconstructs the 2D terminal screen from captured ANSI bytes.
#[must_use]
pub fn replay_ansi_screen(raw: &[u8], rows: usize, cols: usize) -> Vec<String> {
    let mut screen = AnsiScreen::new(rows, cols);
    screen.feed(raw);
    screen.lines()
}

/// Incremental CSI `H` terminal grid replayer for asserting screen contents.
pub struct AnsiScreen {
    rows: usize,
    cols: usize,
    grid: Vec<Vec<char>>,
    r: usize,
    c: usize,
}

impl AnsiScreen {
    #[must_use]
    pub fn new(rows: usize, cols: usize) -> Self {
        Self {
            rows,
            cols,
            grid: vec![vec![' '; cols]; rows],
            r: 0,
            c: 0,
        }
    }

    pub fn feed(&mut self, raw: &[u8]) {
        let text = String::from_utf8_lossy(raw);
        let chars: Vec<char> = text.chars().collect();
        let mut i = 0usize;
        while i < chars.len() {
            if chars[i] == '\x1b' && i + 1 < chars.len() && chars[i + 1] == '[' {
                let mut j = i + 2;
                while j < chars.len()
                    && (chars[j].is_ascii_digit() || matches!(chars[j], ';' | '?' | ':'))
                {
                    j += 1;
                }
                if j < chars.len()
                    && (chars[j].is_ascii_alphabetic() || matches!(chars[j], '@' | '`'))
                {
                    if chars[j] == 'H' {
                        let params: String = chars[i + 2..j].iter().collect();
                        let mut parts = params.split(';');
                        let row_1: usize = parts
                            .next()
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(1)
                            .max(1);
                        let col_1: usize = parts
                            .next()
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(1)
                            .max(1);
                        self.r = row_1 - 1;
                        self.c = col_1 - 1;
                    }
                    i = j + 1;
                    continue;
                }
            }
            if !chars[i].is_control() {
                if self.r < self.rows && self.c < self.cols {
                    self.grid[self.r][self.c] = chars[i];
                }
                self.c += 1;
            }
            i += 1;
        }
    }

    #[must_use]
    pub fn lines(&self) -> Vec<String> {
        self.grid.iter().map(|row| row.iter().collect()).collect()
    }
}
