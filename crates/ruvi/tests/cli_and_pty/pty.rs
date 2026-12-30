//! Drives `ruvi` in a real terminal for the tests of this file.

use super::*;

pub(crate) struct PtyRunOutput {
    pub(crate) exit_code: i32,
    pub(crate) pty_bytes: Vec<u8>,
}

/// Runs `ruvi` in a terminal of 80 columns and 24 rows: see [`run_ruvi_in_sized_pty`].
pub(crate) fn run_ruvi_in_pty(
    args: &[&str],
    xdg_root: &Path,
    stdin_pipe: Option<&[u8]>,
    interactions: &[(&[u8], &[u8])],
) -> PtyRunOutput {
    run_ruvi_in_sized_pty((80, 24), args, xdg_root, stdin_pipe, interactions)
}

/// Runs `ruvi` under a real PTY of `(cols, rows)` (with `setsid` + `TIOCSCTTY` so `/dev/tty` works)
/// using Python's stdlib `pty` module. Sends each step's bytes after waiting for
/// `wait_for` (or Frame 1 end marker `\x1b[?2026l` for the initial wait).
#[expect(clippy::too_many_lines, reason = "legacy, see AGENTS.md rule 9")]
pub(crate) fn run_ruvi_in_sized_pty(
    (cols, rows): (u16, u16),
    args: &[&str],
    xdg_root: &Path,
    stdin_pipe: Option<&[u8]>,
    interactions: &[(&[u8], &[u8])],
) -> PtyRunOutput {
    let config_home = xdg_root.join("config");
    // These tests pin screen columns and the status line from before the
    // fold marker column and the key hints popup.
    let config_file = config_home.join("ruvi").join("config.toml");
    if !config_file.exists() {
        std::fs::create_dir_all(config_file.parent().unwrap()).unwrap();
        std::fs::write(
            &config_file,
            "config_version = 2\nfoldcolumn = false\nwhich_key = false\n[cmdline_completion]\nenabled = false\n[statusline]\nstyle = \"classic\"\n",
        )
        .unwrap();
    }
    let data_home = xdg_root.join("data");
    let state_home = xdg_root.join("state");

    let mut script = String::from(
        r#"
import base64, fcntl, os, pty, select, struct, subprocess, sys, termios, time

bin_path = sys.argv[1]
args = sys.argv[2:]
stdin_b64 = os.environ.get("TEST_STDIN_B64", "")
steps_raw = os.environ.get("TEST_STEPS", "")

master, slave = pty.openpty()
fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", int(os.environ["TEST_ROWS"]), int(os.environ["TEST_COLS"]), 0, 0))

def setup_ctty():
    os.setsid()
    fcntl.ioctl(slave, termios.TIOCSCTTY, 0)

stdin_arg = subprocess.PIPE if stdin_b64 != "" else slave
proc = subprocess.Popen(
    [bin_path] + args,
    stdin=stdin_arg,
    stdout=slave,
    stderr=slave,
    preexec_fn=setup_ctty,
    close_fds=True,
)
os.close(slave)

if stdin_b64 != "":
    proc.stdin.write(base64.b64decode(stdin_b64))
    proc.stdin.close()

captured = bytearray()
cursor = 0

def read_until(needle, start_pos, timeout=5.0):
    deadline = time.monotonic() + timeout
    while True:
        found = captured.find(needle, start_pos)
        if found >= 0:
            return found + len(needle)
        rem = deadline - time.monotonic()
        if rem <= 0:
            raise TimeoutError(f"timed out waiting for {needle!r}; got {bytes(captured)!r}")
        r, _, _ = select.select([master], [], [], rem)
        if not r:
            continue
        try:
            chunk = os.read(master, 65536)
        except OSError:
            return len(captured)
        if not chunk:
            return len(captured)
        captured.extend(chunk)

for pair in steps_raw.split(";"):
    if not pair:
        continue
    wait_b64, send_b64 = pair.split(":")
    wait_bytes = base64.b64decode(wait_b64)
    send_bytes = base64.b64decode(send_b64)
    found_end = read_until(wait_bytes, cursor) if wait_bytes else len(captured)
    # A step that sends nothing leaves the rest of its frame to the next one.
    cursor = len(captured) if send_bytes else found_end
    if send_bytes:
        os.write(master, send_bytes)

deadline = time.monotonic() + 5.0
while time.monotonic() < deadline:
    r, _, _ = select.select([master], [], [], 0.05)
    if r:
        try:
            chunk = os.read(master, 65536)
        except OSError:
            break
        if not chunk:
            break
        captured.extend(chunk)
    elif proc.poll() is not None:
        break

rc = proc.wait(timeout=5.0)
try:
    os.close(master)
except OSError:
    pass

sys.stdout.buffer.write(struct.pack("<i", rc))
sys.stdout.buffer.write(captured)
"#,
    );
    let _ = &mut script;

    // Encode steps as wait_b64:send_b64;...
    let mut encoded_steps = String::new();
    for (i, (wait_for, send)) in interactions.iter().enumerate() {
        if i > 0 {
            encoded_steps.push(';');
        }
        encoded_steps.push_str(&b64(wait_for));
        encoded_steps.push(':');
        encoded_steps.push_str(&b64(send));
    }

    let mut cmd = Command::new("python3");
    cmd.arg("-c")
        .arg(&script)
        .arg(RUVI_BIN)
        .args(args)
        .env("XDG_CONFIG_HOME", &config_home)
        .env("XDG_DATA_HOME", &data_home)
        .env("XDG_STATE_HOME", &state_home)
        .env("TEST_COLS", cols.to_string())
        .env("TEST_ROWS", rows.to_string())
        // A shell may export these; they would hide a terminal without a size.
        .env_remove("COLUMNS")
        .env_remove("LINES")
        .env("TEST_STEPS", &encoded_steps);

    if let Some(bytes) = stdin_pipe {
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
    let rc = i32::from_le_bytes(output.stdout[..4].try_into().unwrap());
    let pty_bytes = output.stdout[4..].to_vec();
    PtyRunOutput {
        exit_code: rc,
        pty_bytes,
    }
}

pub(crate) fn b64(input: &[u8]) -> String {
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
