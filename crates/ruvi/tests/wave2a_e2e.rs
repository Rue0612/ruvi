#![forbid(unsafe_code)]
//! Wave 2A end-to-end PTY integration tests for `ruvi` multi-window splits,
//! tabpages, tabline/pane mouse hit-testing, Visual mode rendering + focus-change
//! exit, `scrollbind` mouse wheel, `splitright` config, and
//! extended `ThemeFile` palette loading.

use std::fs;
use std::path::Path;
use std::process::Command;

use tempfile::tempdir;

const RUVI_BIN: &str = env!("CARGO_BIN_EXE_ruvi");

#[expect(clippy::too_many_lines, reason = "legacy, see AGENTS.md rule 9")]
fn run_ruvi_pty(
    args: &[&str],
    xdg_root: &Path,
    rows: u16,
    cols: u16,
    steps: &[(&[u8], &[u8])],
) -> (i32, Vec<u8>) {
    let config_home = xdg_root.join("config");
    // These tests pin screen columns from before the fold marker column. The
    // terminal has no splits (decision 0050), so the two panes they need come
    // from `:diffsplit`, with the diff turned off again.
    let config_file = config_home.join("ruvi").join("config.toml");
    if !config_file.exists() {
        std::fs::create_dir_all(config_file.parent().unwrap()).unwrap();
        std::fs::write(
            &config_file,
            "config_version = 4\nfoldcolumn = false\nwhich_key = false\n[cmdline_completion]\nenabled = false\n[statusline]\nstyle = \"classic\"\n",
        )
        .unwrap();
    }
    let data_home = xdg_root.join("data");
    let state_home = xdg_root.join("state");

    let script = r#"
import base64, fcntl, os, pty, select, struct, subprocess, sys, termios, time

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
            raise TimeoutError(f"timed out waiting for {needle!r}; tail={bytes(captured[start_pos:])!r}")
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

def drain_quiet(quiet_sec=0.08, max_wait=1.5):
    end_by = time.monotonic() + max_wait
    while time.monotonic() < end_by:
        r, _, _ = select.select([master], [], [], quiet_sec)
        if not r:
            return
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
    if wait_bytes == b"__IDLE__":
        drain_quiet()
    elif wait_bytes:
        read_until(wait_bytes, cursor)
        drain_quiet(0.03, 0.2)
    cursor = len(captured)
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
    let raw_bytes = output.stdout[4..].to_vec();
    (rc, raw_bytes)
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

/// Reconstructs the 2D terminal screen from captured ANSI bytes.
fn replay_ansi_screen(raw: &[u8], rows: usize, cols: usize) -> Vec<String> {
    let mut screen = AnsiScreen::new(rows, cols);
    screen.feed(raw);
    screen.lines()
}

struct AnsiScreen {
    rows: usize,
    cols: usize,
    grid: Vec<Vec<char>>,
    r: usize,
    c: usize,
}

impl AnsiScreen {
    fn new(rows: usize, cols: usize) -> Self {
        Self {
            rows,
            cols,
            grid: vec![vec![' '; cols]; rows],
            r: 0,
            c: 0,
        }
    }

    fn feed(&mut self, raw: &[u8]) {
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

    fn lines(&self) -> Vec<String> {
        self.grid.iter().map(|row| row.iter().collect()).collect()
    }
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn rfind_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).rposition(|w| w == needle)
}

#[test]
fn pty_splits_mouse_click_focus_and_visual_exit() {
    let xdg = tempdir().unwrap();
    let work = tempdir().unwrap();
    let left_file = work.path().join("left.txt");
    let right_file = work.path().join("right.txt");
    fs::write(&left_file, "left_alpha\nleft_beta\n").unwrap();
    fs::write(&right_file, "right_one\nright_two\n").unwrap();

    let vsplit_cmd = format!(":diffsplit {}\r", right_file.display());
    let (rc, raw) = run_ruvi_pty(
        &[left_file.to_str().unwrap()],
        xdg.path(),
        12,
        80,
        &[
            (b"\x1b[?2026l", vsplit_cmd.as_bytes()),
            // Enter Visual Char mode in right pane, extend 2 chars -> emits "VISU" delta
            (b"right_one", b":diffoff!\r"),
            (b"__IDLE__", b"vll"),
            // Click left pane at 1-based (col=9, row=2) -> 0-based (col=8, row=1) = 'f' in "left_beta"
            (b"VISU", b"\x1b[<0;9;2M"),
            // Wait for redraw showing 2:3 on left statusline, then close both splits
            (b"2:3", b":q\r"),
            (b"__IDLE__", b":q\r"),
        ],
    );
    assert_eq!(rc, 0);

    let pos_2_3 = find_subslice(&raw, b"2:3").expect("expected 2:3 in PTY stream");
    let end_frame =
        find_subslice(&raw[pos_2_3..], b"\x1b[?2026l").map_or(raw.len(), |rel| pos_2_3 + rel + 8);
    let screen = replay_ansi_screen(&raw[..end_frame], 12, 80);

    // Vertical divider '│' must separate the two panes at column 39.
    assert_eq!(
        screen[0].chars().nth(39),
        Some('│'),
        "expected vertical divider at col 39, got row 0: {:?}",
        screen[0]
    );
    assert!(
        screen[10].contains("NORMAL"),
        "expected NORMAL mode after Visual exit on split click, got statusline: {:?}",
        screen[10]
    );
    assert!(
        screen[10].contains("2:3"),
        "expected cursor 2:3 in left pane, got statusline: {:?}",
        screen[10]
    );
}

#[test]
fn pty_tabline_click_switches_tabs_and_exits_visual() {
    let xdg = tempdir().unwrap();
    let work = tempdir().unwrap();
    let tab1_file = work.path().join("tab_one.txt");
    fs::write(&tab1_file, "first_tab_body\n").unwrap();

    let (rc, raw) = run_ruvi_pty(
        &[tab1_file.to_str().unwrap()],
        xdg.path(),
        12,
        80,
        &[
            (b"\x1b[?2026l", b":tabnew\r"),
            (b"tab_one.txt", b"isecond_tab\x1b"),
            (b"NORMAL", b"v"),
            // Click Tab 1 on row 0 (1-based row=1, col=2)
            (b"VISU", b"\x1b[<0;2;1M"),
            // Wait until Tab 1 body is redrawn, then close Tab 1 and force-quit Tab 2
            (b"first_tab_body", b":q\r"),
            (b"__IDLE__", b":q!\r"),
        ],
    );
    assert_eq!(rc, 0);

    // Last occurrence of `first_tab_body` is when Tab 1 was switched back into view.
    let pos_body =
        rfind_subslice(&raw, b"first_tab_body").expect("expected tab 1 body after click");
    let end_frame =
        find_subslice(&raw[pos_body..], b"\x1b[?2026l").map_or(raw.len(), |rel| pos_body + rel + 8);
    let screen = replay_ansi_screen(&raw[..end_frame], 12, 80);

    assert!(
        screen[0].contains("tab_one.txt"),
        "expected tabline on row 0 containing tab_one.txt, got {:?}",
        screen[0]
    );
    assert!(
        screen[10].contains("NORMAL"),
        "expected NORMAL mode after tabline click exited Visual, got {:?}",
        screen[10]
    );
}

#[test]
fn pty_scrollbind_mouse_wheel_scrolls_hovered_and_sibling_panes() {
    let xdg = tempdir().unwrap();
    let work = tempdir().unwrap();
    let left_file = work.path().join("sb_left.txt");
    let right_file = work.path().join("sb_right.txt");
    let content: String = (0..30).map(|i| format!("row_{i:02}\n")).collect();
    fs::write(&left_file, &content).unwrap();
    fs::write(&right_file, &content).unwrap();

    let vsplit_cmd = format!(":diffsplit {}\r", right_file.display());
    let (rc, raw) = run_ruvi_pty(
        &[left_file.to_str().unwrap()],
        xdg.path(),
        10,
        60,
        &[
            (b"\x1b[?2026l", vsplit_cmd.as_bytes()),
            (b"row_00", b":diffoff!\r"),
            (b"__IDLE__", b":set scrollbind\r"),
            (b"__IDLE__", b"\x17h"),
            (b"__IDLE__", b":set scrollbind\r"),
            // Scroll down over the inactive RIGHT split (1-based col=45, row=3) using SGR button 65.
            (b"__IDLE__", b"\x1b[<65;45;3M"),
            (b"__IDLE__", b":q\r"),
            (b"__IDLE__", b":q\r"),
        ],
    );
    assert_eq!(rc, 0);

    // Walk every synchronized frame and verify both panes simultaneously display `row_03` at row 0.
    let marker = b"\x1b[?2026l";
    let mut screen = AnsiScreen::new(10, 60);
    let mut offset = 0usize;
    let mut saw_both_scrolled = false;
    while let Some(rel) = find_subslice(&raw[offset..], marker) {
        let end = offset + rel + marker.len();
        screen.feed(&raw[offset..end]);
        offset = end;
        let lines = screen.lines();
        let left_part: String = lines[0].chars().take(29).collect();
        let right_part: String = lines[0].chars().skip(30).collect();
        if left_part.contains("row_03") && right_part.contains("row_03") {
            saw_both_scrolled = true;
            break;
        }
    }
    assert!(
        saw_both_scrolled,
        "expected both left and right panes to scroll to row_03 simultaneously via scrollbind"
    );
}

#[test]
fn pty_extended_theme_fields_and_splitright_config() {
    let xdg = tempdir().unwrap();
    let cfg_dir = xdg.path().join("config").join("ruvi");
    let themes_dir = cfg_dir.join("themes");
    fs::create_dir_all(&themes_dir).unwrap();

    fs::write(
        cfg_dir.join("config.toml"),
        r#"
config_version = 4
theme = "wave2a"
splitright = false
"#,
    )
    .unwrap();
    fs::write(
        themes_dir.join("wave2a.toml"),
        r##"
inherits = "catppuccin-mocha"
visual_bg = "#12AB34"
divider_fg = "#56CD78"
tabline_active_bg = "#9A12BC"
statusline_inactive_bg = "#345678"
"##,
    )
    .unwrap();

    let work = tempdir().unwrap();
    let f1 = work.path().join("first.txt");
    let f2 = work.path().join("second.txt");
    fs::write(&f1, "first_content\n").unwrap();
    fs::write(&f2, "second_content\n").unwrap();

    let vsplit_cmd = format!(":diffsplit {}\r", f2.display());
    let (rc, raw_bytes) = run_ruvi_pty(
        &[f1.to_str().unwrap()],
        xdg.path(),
        12,
        80,
        &[
            (b"\x1b[?2026l", vsplit_cmd.as_bytes()),
            (b"__IDLE__", b":diffoff!\r"),
            (b"__IDLE__", b"vll"),
            (b"\x1b[48;2;18;171;52m", b"\x1b"),
            (b"__IDLE__", b":tabnew\r"),
            (b"\x1b[48;2;154;18;188m", b":q\r"),
            (b"__IDLE__", b":q\r"),
            (b"__IDLE__", b":q\r"),
        ],
    );
    assert_eq!(rc, 0);

    let ansi = String::from_utf8_lossy(&raw_bytes);
    // visual_bg #12AB34 -> 18;171;52
    assert!(ansi.contains("\x1b[48;2;18;171;52m"));
    // divider_fg #56CD78 -> 86;205;120
    assert!(ansi.contains("\x1b[38;2;86;205;120m"));
    // statusline_inactive_bg #345678 -> 52;86;120
    assert!(ansi.contains("\x1b[48;2;52;86;120m"));
    // tabline_active_bg #9A12BC -> 154;18;188
    assert!(ansi.contains("\x1b[48;2;154;18;188m"));

    // Verify splitright=false placed `second_content` on the LEFT and `first_content` on the RIGHT.
    let pos_second = find_subslice(&raw_bytes, b"second_content").expect("expected second_content");
    let end_frame = find_subslice(&raw_bytes[pos_second..], b"\x1b[?2026l")
        .map_or(raw_bytes.len(), |rel| pos_second + rel + 8);
    let screen = replay_ansi_screen(&raw_bytes[..end_frame], 12, 80);

    let left_half: String = screen[0].chars().take(39).collect();
    let right_half: String = screen[0].chars().skip(40).collect();
    assert!(
        left_half.contains("second_content"),
        "expected second_content on LEFT when splitright=false, got {left_half:?}"
    );
    assert!(
        right_half.contains("first_content"),
        "expected first_content on RIGHT when splitright=false, got {right_half:?}"
    );
}
