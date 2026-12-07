#![forbid(unsafe_code)]
//! Gate 2 empirical challenger boundary and PTY regression tests for `ruvi`.

use std::fs;
use std::path::Path;
use std::process::Command;

use tempfile::tempdir;

const RUVI_BIN: &str = env!("CARGO_BIN_EXE_ruvi");

fn run_ruvi_pty_screen(
    args: &[&str],
    xdg_root: &Path,
    rows: u16,
    cols: u16,
    steps: &[(&[u8], &[u8])],
) -> (i32, Vec<String>) {
    let config_home = xdg_root.join("config");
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

fn b64(input: &[u8]) -> String {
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

#[test]
fn pty_theme_cycle_missing_parent_and_malformed_config_fall_back_gracefully() {
    let dir = tempdir().unwrap();
    let cfg_dir = dir.path().join("config").join("ruvi");
    let themes_dir = cfg_dir.join("themes");
    fs::create_dir_all(&themes_dir).unwrap();

    // Theme cycle A -> B -> A + malformed config.toml
    fs::write(themes_dir.join("a.toml"), "inherits = \"b\"\n").unwrap();
    fs::write(themes_dir.join("b.toml"), "inherits = \"a\"\n").unwrap();
    fs::write(cfg_dir.join("config.toml"), "number = [broken\n").unwrap();
    let (rc1, scr1) = run_ruvi_pty_screen(&[], dir.path(), 10, 40, &[(b"\x1b[?2026l", b":q\r")]);
    assert_eq!(rc1, 0);
    assert!(scr1[8].contains("[No Name]"));

    // Valid config pointing at cyclic theme -> falls back to builtin catppuccin-mocha
    fs::write(cfg_dir.join("config.toml"), "theme = \"a\"\n").unwrap();
    let (rc2, scr2) = run_ruvi_pty_screen(&[], dir.path(), 10, 40, &[(b"\x1b[?2026l", b":q\r")]);
    assert_eq!(rc2, 0);
    assert!(scr2[8].contains("[No Name]"));

    // Missing theme parent -> falls back gracefully
    fs::write(themes_dir.join("orphan.toml"), "inherits = \"missing\"\n").unwrap();
    fs::write(cfg_dir.join("config.toml"), "theme = \"orphan\"\n").unwrap();
    let (rc3, scr3) = run_ruvi_pty_screen(&[], dir.path(), 10, 40, &[(b"\x1b[?2026l", b":q\r")]);
    assert_eq!(rc3, 0);
    assert!(scr3[8].contains("[No Name]"));
}

#[test]
fn pty_cli_existing_colon_filename_opens_without_splitting_coords() {
    let xdg = tempdir().unwrap();
    let work = tempdir().unwrap();
    let colon_file = work.path().join("a:10:20");
    fs::write(&colon_file, "colon-payload\n").unwrap();

    let (rc, scr) = run_ruvi_pty_screen(
        &[colon_file.to_str().unwrap()],
        xdg.path(),
        10,
        40,
        &[(b"\x1b[?2026l", b":q\r")],
    );
    assert_eq!(rc, 0);
    assert!(scr[0].contains("colon-payload"));
}

/// Regression test for `handle_mouse_event` in `crates/ruvi/src/main.rs`:
/// `entry.byte_range.start` is line-relative, not buffer-global, so passing it to
/// `buf.rope().byte_to_char(...)` breaks mouse clicks on wrapped continuation rows
/// after line 0.
#[test]
fn pty_mouse_click_on_wrapped_line_continuation_after_line_zero() {
    let xdg = tempdir().unwrap();
    let work = tempdir().unwrap();
    let f = work.path().join("wrap.txt");
    fs::write(&f, "first\n0123456789abcdefghij\n").unwrap();

    // Terminal 20x10 -> gutter=6, text_cols=14.
    // Row 0: "    1 first"
    // Row 1: "    2 0123456789abcd"
    // Row 2: "      efghij"
    // Click 1-based (row=3, col=7) -> 0-based (row=2, col=6 = 'e' at line 2 col 15 -> "2:15").
    let (rc, screen) = run_ruvi_pty_screen(
        &[f.to_str().unwrap()],
        xdg.path(),
        10,
        20,
        &[(b"\x1b[?2026l", b"\x1b[<0;7;3M"), (b"\x1b[?2026l", b":q\r")],
    );
    assert_eq!(rc, 0);
    assert!(
        screen[8].contains("2:15"),
        "expected statusline cursor 2:15 on wrapped continuation click, got statusline: {:?}",
        screen[8]
    );
}

/// Regression test for `handle_mouse_event` in `crates/ruvi/src/main.rs`:
/// mouse column must map display columns through `DisplayMap::visual_to_buffer`
/// rather than treating screen columns as raw character offsets (which breaks on tabs).
#[test]
fn pty_mouse_click_after_tab_uses_display_columns() {
    let xdg = tempdir().unwrap();
    let work = tempdir().unwrap();
    let f = work.path().join("tabs.txt");
    fs::write(&f, "\thello_world\n").unwrap();

    // Terminal 40x10 -> gutter=6, tabstop=8 -> '\t' spans screen cols 6..14, 'h' is at 0-based col 14 (1-based 15).
    // Click 1-based (row=1, col=15) -> should place cursor on 'h' ("1:2"), not 'd' ("1:9").
    let (rc, screen) = run_ruvi_pty_screen(
        &[f.to_str().unwrap()],
        xdg.path(),
        10,
        40,
        &[
            (b"\x1b[?2026l", b"\x1b[<0;15;1M"),
            (b"\x1b[?2026l", b":q\r"),
        ],
    );
    assert_eq!(rc, 0);
    assert!(
        screen[8].contains("1:2"),
        "expected statusline cursor 1:2 when clicking 'h' after tab, got statusline: {:?}",
        screen[8]
    );
}

#[test]
fn pty_mouse_click_breakindent_wide_graphemes_and_nowrap_horizontal_scroll() {
    let xdg = tempdir().unwrap();
    let work = tempdir().unwrap();

    // 1. Wrapped line with breakindent (2 spaces) + wide graphemes ("  🦀界abcdefghij")
    // Terminal 20x10 -> gutter=6, text_cols=14.
    // vrow 0: "  🦀界abcdefgh" (2 + 2 + 2 + 8 = 14)
    // vrow 1: "  " (breakindent=2) + "ij" -> 'i' is at 0-based col 8 (1-based 9), row 1 (1-based 2).
    // Click on 'i' (1-based row=2, col=9) -> char 13 (1-based 1:13).
    let f_wrap = work.path().join("bi_wide.txt");
    fs::write(&f_wrap, "  🦀界abcdefghij\n").unwrap();
    let (rc1, scr1) = run_ruvi_pty_screen(
        &[f_wrap.to_str().unwrap()],
        xdg.path(),
        10,
        20,
        &[(b"\x1b[?2026l", b"\x1b[<0;9;2M"), (b"\x1b[?2026l", b":q\r")],
    );
    assert_eq!(rc1, 0);
    assert!(
        scr1[8].contains("1:13"),
        "expected statusline 1:13 on breakindent continuation click, got {:?}",
        scr1[8]
    );

    // Clicking second column of wide emoji '🦀' (screen col 9 = 1-based 10, row 1) lands on '🦀' (1:3)
    let (rc2, scr2) = run_ruvi_pty_screen(
        &[f_wrap.to_str().unwrap()],
        xdg.path(),
        10,
        20,
        &[
            (b"\x1b[?2026l", b"\x1b[<0;10;1M"),
            (b"\x1b[?2026l", b":q\r"),
        ],
    );
    assert_eq!(rc2, 0);
    assert!(
        scr2[8].contains("1:3"),
        "expected statusline 1:3 when clicking second half of 🦀, got {:?}",
        scr2[8]
    );

    // 2. wrap = false with horizontal left_col scrolling:
    // Toggle wrap off (` uw`), jump `$` on a 30-char line in 20x10 (text_cols=14 -> left_col=16),
    // then click first text cell (gutter=6 -> 1-based col 7, row 1) -> lands at 1:17!
    let f_nowrap = work.path().join("nowrap.txt");
    fs::write(&f_nowrap, "0123456789ABCDEFGHIJKLMNOPQRST\n").unwrap();
    let (rc3, scr3) = run_ruvi_pty_screen(
        &[f_nowrap.to_str().unwrap()],
        xdg.path(),
        10,
        20,
        &[
            (b"\x1b[?2026l", b" uw$"),
            (b"1:30", b"\x1b[<0;7;1M"),
            (b"\x1b[?2026l", b":q\r"),
        ],
    );
    assert_eq!(rc3, 0);
    assert!(
        scr3[8].contains("1:17"),
        "expected statusline 1:17 when clicking scrolled nowrap line, got {:?}",
        scr3[8]
    );
}
