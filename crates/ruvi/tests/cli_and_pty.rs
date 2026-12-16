#![forbid(unsafe_code)]
//! Black-box CLI, non-TTY guard, piped-stdin, PTY rendering, Ex-command, and
//! XDG config/theme/permissions integration tests for `ruvi`.

use std::fs;
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};

use tempfile::tempdir;

const RUVI_BIN: &str = env!("CARGO_BIN_EXE_ruvi");

struct PtyRunOutput {
    exit_code: i32,
    pty_bytes: Vec<u8>,
}

/// Runs `ruvi` under a real PTY (with `setsid` + `TIOCSCTTY` so `/dev/tty` works)
/// using Python's stdlib `pty` module. Sends each step's bytes after waiting for
/// `wait_for` (or Frame 1 end marker `\x1b[?2026l` for the initial wait).
#[expect(clippy::too_many_lines, reason = "legacy, see AGENTS.md rule 9")]
fn run_ruvi_in_pty(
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
fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 24, 80, 0, 0))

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
        if needle and needle in captured[start_pos:]:
            return
        rem = deadline - time.monotonic()
        if rem <= 0:
            raise TimeoutError(f"timed out waiting for {needle!r}; got {bytes(captured)!r}")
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
fn help_and_version_succeed_even_when_stdout_is_piped() {
    for flag in ["--help", "--version"] {
        let mut child = Command::new(RUVI_BIN)
            .arg(flag)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn ruvi");

        let mut stdout_str = String::new();
        child
            .stdout
            .take()
            .unwrap()
            .read_to_string(&mut stdout_str)
            .unwrap();
        let status = child.wait().unwrap();
        assert!(status.success(), "{flag} failed with {status}");
        assert!(
            stdout_str.contains("ruvi"),
            "{flag} stdout did not mention ruvi: {stdout_str:?}"
        );
    }
}

#[test]
fn non_tty_stdout_without_help_or_version_exits_nonzero_with_clean_stderr() {
    let out = Command::new(RUVI_BIN)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .expect("run ruvi with piped stdout");

    assert_eq!(out.status.code(), Some(1));
    assert!(
        out.stdout.is_empty(),
        "expected empty stdout on non-TTY guard, got {:?}",
        String::from_utf8_lossy(&out.stdout)
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("not a terminal"),
        "expected clean TTY error on stderr, got {stderr:?}"
    );
}

#[test]
fn pty_boot_emits_dec2026_frame1_and_clean_quit_exits_zero() {
    let xdg = tempdir().unwrap();
    let res = run_ruvi_in_pty(&[], xdg.path(), None, &[(b"\x1b[?2026l", b":q\r")]);
    assert_eq!(res.exit_code, 0);

    let text = String::from_utf8_lossy(&res.pty_bytes);
    assert!(text.contains("\x1b[?2026h"));
    assert!(text.contains("\x1b[?2026l"));
    assert!(text.contains("NORMAL"));
    assert!(text.contains("[No Name]"));
}

#[test]
fn pty_leader_shows_key_hints_and_escape_closes_them() {
    let xdg = tempdir().unwrap();
    let config = xdg.path().join("config").join("ruvi").join("config.toml");
    std::fs::create_dir_all(config.parent().unwrap()).unwrap();
    std::fs::write(
        &config,
        "config_version = 2\nfoldcolumn = false\nhave_nerd_font = false\n[statusline]\nstyle = \"classic\"\n",
    )
    .unwrap();
    let res = run_ruvi_in_pty(
        &[],
        xdg.path(),
        None,
        &[
            (b"\x1b[?2026l", b" "),
            (b"Toggle [Z]fold", b"u"),
            // The breadcrumb `<leader> » u` (frames are cell diffs, so wait on new text).
            ("»".as_bytes(), b"\x1b"),
            (b"NORMAL", b":q\r"),
        ],
    );
    assert_eq!(res.exit_code, 0);
    let text = String::from_utf8_lossy(&res.pty_bytes);
    assert!(text.contains("+[U]I toggle"), "{text:?}");
    assert!(text.contains("<esc>"), "{text:?}");
}

#[test]
fn pty_piped_stdin_with_non_utf8_opens_readonly_and_force_quits() {
    let xdg = tempdir().unwrap();
    // Invalid UTF-8 byte 0xFF triggers lossy decoding + readonly [RO]
    let payload = b"hello\xffworld\nline two\n";
    let res = run_ruvi_in_pty(
        &[],
        xdg.path(),
        Some(payload),
        &[(b"\x1b[?2026l", b":q!\r")],
    );
    assert_eq!(res.exit_code, 0);

    let text = String::from_utf8_lossy(&res.pty_bytes);
    assert!(text.contains("hello"));
    assert!(text.contains("world"));
    assert!(
        text.contains("[RO]"),
        "expected [RO] badge for lossy non-UTF-8 stdin, got: {text:?}"
    );
}

#[test]
fn pty_dirty_quit_shows_e37_and_cquit_exits_with_code_1() {
    let xdg = tempdir().unwrap();
    let res = run_ruvi_in_pty(
        &[],
        xdg.path(),
        None,
        &[
            (b"\x1b[?2026l", b"ix"),
            (b"[+]", b"\x1b"),
            (b"NORMAL", b":q\r"),
            (b"E37:", b":cq\r"),
        ],
    );
    assert_eq!(res.exit_code, 1);

    let text = String::from_utf8_lossy(&res.pty_bytes);
    // Note: FrameSerializer skips unchanged space cells between words on the cmdline row,
    // inserting CUP sequences between words.
    assert!(text.contains("E37:"));
    assert!(text.contains("write"));
    assert!(text.contains("change"));
}

#[test]
fn pty_cli_file_line_col_plus_line_and_literal_colon_filename() {
    let xdg = tempdir().unwrap();
    let work = tempdir().unwrap();

    // 1. file:line:col
    let f1 = work.path().join("sample.txt");
    fs::write(&f1, "row1\nrow2\n0123456789\n").unwrap();
    let spec1 = format!("{}:3:5", f1.display());
    let res1 = run_ruvi_in_pty(&[&spec1], xdg.path(), None, &[(b"\x1b[?2026l", b":q\r")]);
    assert_eq!(res1.exit_code, 0);
    let t1 = String::from_utf8_lossy(&res1.pty_bytes);
    assert!(
        t1.contains("3:5"),
        "expected statusline 3:5 for file:line:col, got: {t1:?}"
    );

    // 2. +line file
    let res2 = run_ruvi_in_pty(
        &["+2", f1.to_str().unwrap()],
        xdg.path(),
        None,
        &[(b"\x1b[?2026l", b":q\r")],
    );
    assert_eq!(res2.exit_code, 0);
    let t2 = String::from_utf8_lossy(&res2.pty_bytes);
    assert!(
        t2.contains("2:1"),
        "expected statusline 2:1 for +2 jump, got: {t2:?}"
    );

    // 3. Literal colon-bearing filename (must NOT split on ':')
    let colon_path = work.path().join("foo:12:bar.txt");
    fs::write(&colon_path, "colon-file-content\n").unwrap();
    let res3 = run_ruvi_in_pty(
        &[colon_path.to_str().unwrap()],
        xdg.path(),
        None,
        &[(b"\x1b[?2026l", b":q\r")],
    );
    assert_eq!(res3.exit_code, 0);
    let t3 = String::from_utf8_lossy(&res3.pty_bytes);
    assert!(
        t3.contains("colon-file-content"),
        "expected colon-bearing filename contents to load, got: {t3:?}"
    );
}

#[test]
fn pty_theme_inheritance_config_override_and_secure_log_permissions() {
    let xdg = tempdir().unwrap();
    let config_dir = xdg.path().join("config").join("ruvi");
    let themes_dir = config_dir.join("themes");
    fs::create_dir_all(&themes_dir).unwrap();

    fs::write(
        config_dir.join("config.toml"),
        r#"
config_version = 2
theme = "custom"
relativenumber = true
"#,
    )
    .unwrap();

    // Inherit from built-in catppuccin-mocha and override fg to a distinct RGB (#123456)
    fs::write(
        themes_dir.join("custom.toml"),
        r##"
inherits = "catppuccin-mocha"
fg = "#123456"
statusline_mode_bg = "#AB12CD"
"##,
    )
    .unwrap();

    let work = tempdir().unwrap();
    let f = work.path().join("hello.txt");
    fs::write(&f, "alpha\nbeta\ngamma\n").unwrap();

    let res = run_ruvi_in_pty(
        &[f.to_str().unwrap()],
        xdg.path(),
        None,
        &[(b"\x1b[?2026l", b":q\r")],
    );
    assert_eq!(res.exit_code, 0);

    let text = String::from_utf8_lossy(&res.pty_bytes);
    // Custom inherited theme RGB colors emitted on Frame 1
    assert!(
        text.contains("\x1b[38;2;18;52;86m"),
        "expected inherited fg #123456 in Frame 1 ANSI output"
    );
    assert!(
        text.contains("\x1b[48;2;171;18;205m"),
        "expected custom statusline_mode_bg #AB12CD in Frame 1 ANSI output"
    );

    // XDG state dir created with 0o700 and ruvi.log created with 0o600
    let state_ruvi = xdg.path().join("state").join("ruvi");
    let log_file = state_ruvi.join("ruvi.log");
    assert!(log_file.exists(), "expected ruvi.log to be created");

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let dir_mode = fs::metadata(&state_ruvi).unwrap().permissions().mode() & 0o777;
        let file_mode = fs::metadata(&log_file).unwrap().permissions().mode() & 0o777;
        assert_eq!(dir_mode, 0o700);
        assert_eq!(file_mode, 0o600);
    }
}

#[test]
fn pty_kitty_alternate_keys_super_rejection_and_modifier_non_timeout() {
    let xdg = tempdir().unwrap();
    let work = tempdir().unwrap();
    let f = work.path().join("kitty.txt");
    fs::write(&f, "line1\nline2\nline3\n").unwrap();

    // 1. Move down to line 3 (`jj`), then press `g`, standalone LeftShift modifier (`CSI 57441;2u`),
    //    then `g` (`gg` must still jump back to line 1 `1:1` without timing out on the modifier).
    // 2. Enter Insert (`i`), send Super+x (`CSI 120;9u`, must be ignored), then send Kitty
    //    REPORT_ALTERNATE_KEYS Shift+a (`CSI 97:65;2u`) and Shift+; (`CSI 59:58;2u`) -> inserts "A:".
    // 3. Exit Insert (`\x1b`), save and quit (`:wq\r`).
    let res = run_ruvi_in_pty(
        &[f.to_str().unwrap()],
        xdg.path(),
        None,
        &[
            (b"\x1b[?2026l", b"jj"),
            (b"\x1b[3;7H", b"g\x1b[57441;2ug"),
            (b"\x1b[1;7H", b"i"),
            (b"INSERT", b"\x1b[120;9u\x1b[97:65;2u\x1b[59:58;2u\x1b"),
            (b"NORMAL", b":wq\r"),
        ],
    );
    assert_eq!(res.exit_code, 0);

    let saved = fs::read_to_string(&f).unwrap();
    assert_eq!(saved, "A:line1\nline2\nline3\n");
}
