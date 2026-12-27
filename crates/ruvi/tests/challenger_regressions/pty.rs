//! Drives `ruvi` in a real terminal for the tests of this file.

use super::*;

#[expect(clippy::too_many_lines, reason = "legacy, see AGENTS.md rule 9")]
pub(crate) fn run_ruvi_pty_screen(
    args: &[&str],
    xdg_root: &Path,
    rows: u16,
    cols: u16,
    steps: &[(&[u8], &[u8])],
) -> (i32, Vec<String>) {
    let config_home = xdg_root.join("config");
    // These tests pin screen columns from before the fold marker column.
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

    let script = r#"
import base64, fcntl, os, pty, re, select, struct, subprocess, sys, termios, time

bin_path = sys.argv[1]
rows = int(sys.argv[2])
cols = int(sys.argv[3])
args = sys.argv[4:]
steps_raw = os.environ.get("TEST_STEPS", "")

master, slave = pty.openpty()
fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", rows, cols, 0, 0))

def setup_ctty():
    os.setsid()
    fcntl.ioctl(slave, termios.TIOCSCTTY, 0)

proc = subprocess.Popen(
    [bin_path] + args,
    stdin=slave,
    stdout=slave,
    stderr=slave,
    preexec_fn=setup_ctty,
    close_fds=True,
)
os.close(slave)

captured = bytearray()
cursor = 0

def read_until(needle, start_pos, timeout=5.0):
    deadline = time.monotonic() + timeout
    while True:
        if needle and needle in captured[start_pos:]:
            return
        rem = deadline - time.monotonic()
        if rem <= 0:
            raise TimeoutError(f"timed out waiting for {needle!r}")
        r, _, _ = select.select([master], [], [], rem)
        if not r:
            continue
        try:
            chunk = os.read(master, 65536)
        except OSError:
            return
        if not chunk:
            return
        captured.extend(chunk)

for pair in steps_raw.split(";"):
    if not pair:
        continue
    wait_b64, send_b64 = pair.split(":")
    wait_bytes = base64.b64decode(wait_b64)
    send_bytes = base64.b64decode(send_b64)
    if wait_bytes:
        read_until(wait_bytes, cursor)
    cursor = len(captured)
    if send_bytes:
        os.write(master, send_bytes)
        time.sleep(0.05)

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

screen = [[" "] * cols for _ in range(rows)]
s = bytes(captured).decode("utf-8", "replace")
i = 0
r = 0
c = 0
while i < len(s):
    if s[i] == "\x1b" and i + 1 < len(s) and s[i + 1] == "[":
        m = re.match(r"\x1b\[([0-9;?:]*[A-Za-z@`])", s[i:])
        if m:
            seq = m.group(1)
            if seq.endswith("H"):
                parts = seq[:-1].split(";")
                r = (int(parts[0]) - 1) if len(parts) >= 1 and parts[0] else 0
                c = (int(parts[1]) - 1) if len(parts) >= 2 and parts[1] else 0
            i += len(m.group(0))
            continue
    if ord(s[i]) >= 32:
        if 0 <= r < rows and 0 <= c < cols:
            screen[r][c] = s[i]
        c += 1
    i += 1

sys.stdout.buffer.write(struct.pack("<i", rc))
sys.stdout.buffer.write("\n".join("".join(row) for row in screen).encode("utf-8"))
"#;

    let mut encoded_steps = String::new();
    for (i, (wait_for, send)) in steps.iter().enumerate() {
        if i > 0 {
            encoded_steps.push(';');
        }
        encoded_steps.push_str(&b64(wait_for));
        encoded_steps.push(':');
        encoded_steps.push_str(&b64(send));
    }

    let output = Command::new("python3")
        .arg("-c")
        .arg(script)
        .arg(RUVI_BIN)
        .arg(rows.to_string())
        .arg(cols.to_string())
        .args(args)
        .env("XDG_CONFIG_HOME", &config_home)
        .env("XDG_DATA_HOME", &data_home)
        .env("XDG_STATE_HOME", &state_home)
        .env("TEST_STEPS", &encoded_steps)
        .output()
        .expect("run python3 pty harness");

    assert!(
        output.status.success(),
        "pty harness failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let rc = i32::from_le_bytes(output.stdout[..4].try_into().unwrap());
    let screen_str = String::from_utf8_lossy(&output.stdout[4..]);
    let lines = screen_str.lines().map(str::to_owned).collect();
    (rc, lines)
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
