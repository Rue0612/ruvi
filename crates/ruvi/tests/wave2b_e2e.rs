#![forbid(unsafe_code)]
//! Wave 2B end-to-end PTY integration tests covering:
//! - `FileTree` (`ruvi <dir>`, `\` toggle, `<CR>` open)
//! - `:help [topic]` split + `E149:` error
//! - `:confirm q` (`[S]ave / [D]iscard / [C]ancel`) and `:cq` exit code `1`
//! - `/` search + `:%s/.../.../g` `inccommand=split` live preview
//! - `FileWatcher` theme hot-reload + `autoread` clean reload vs dirty `WARN:`
//! - Cross-session `undofile` and `state.bin` persistence under isolated `XDG_DATA_HOME`

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use tempfile::tempdir;

const RUVI_BIN: &str = env!("CARGO_BIN_EXE_ruvi");

enum PtyStep<'a> {
    WaitAndSend { wait: &'a [u8], send: &'a [u8] },
    SleepMs(u64),
    WriteFile { path: &'a Path, content: &'a str },
}

#[expect(clippy::too_many_lines, reason = "legacy, see AGENTS.md rule 9")]
fn run_ruvi_pty_steps(
    args: &[&str],
    xdg_root: &Path,
    rows: u16,
    cols: u16,
    steps: &[PtyStep<'_>],
) -> (i32, Vec<u8>) {
    let config_home = xdg_root.join("config");
    // These tests wait for the classic statusline's `NORMAL` badge.
    let config_file = config_home.join("ruvi").join("config.toml");
    if !config_file.exists() {
        fs::create_dir_all(config_file.parent().unwrap()).unwrap();
        fs::write(&config_file, "[statusline]\nstyle = \"classic\"\n").unwrap();
    }
    let data_home = xdg_root.join("data");
    let state_home = xdg_root.join("state");

    let script = r#"
import base64, fcntl, json, os, pty, select, struct, subprocess, sys, termios, time

bin_path = sys.argv[1]
rows = int(sys.argv[2])
cols = int(sys.argv[3])
args = sys.argv[4:]
steps = json.loads(os.environ.get("TEST_STEPS_JSON", "[]"))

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

for step in steps:
    kind = step["kind"]
    if kind == "wait_send":
        wait_bytes = base64.b64decode(step["wait"])
        send_bytes = base64.b64decode(step["send"])
        if wait_bytes == b"__IDLE__":
            drain_quiet()
        elif wait_bytes:
            read_until(wait_bytes, cursor)
            drain_quiet(0.03, 0.2)
        cursor = len(captured)
        if send_bytes:
            os.write(master, send_bytes)
    elif kind == "sleep":
        time.sleep(step["ms"] / 1000.0)
        drain_quiet(0.02, 0.05)
    elif kind == "write_file":
        path = step["path"]
        content = step["content"]
        with open(path, "w", encoding="utf-8") as fh:
            fh.write(content)
            fh.flush()
            os.fsync(fh.fileno())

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

    let mut json_items = Vec::with_capacity(steps.len());
    for step in steps {
        match step {
            PtyStep::WaitAndSend { wait, send } => {
                json_items.push(format!(
                    r#"{{"kind":"wait_send","wait":"{}","send":"{}"}}"#,
                    b64(wait),
                    b64(send)
                ));
            }
            PtyStep::SleepMs(ms) => {
                json_items.push(format!(r#"{{"kind":"sleep","ms":{ms}}}"#));
            }
            PtyStep::WriteFile { path, content } => {
                json_items.push(format!(
                    r#"{{"kind":"write_file","path":{},"content":{}}}"#,
                    json_escape(path.to_str().expect("utf8 path")),
                    json_escape(content),
                ));
            }
        }
    }
    let steps_json = format!("[{}]", json_items.join(","));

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
        .env("TEST_STEPS_JSON", &steps_json)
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

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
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

fn run_ruvi_pty(
    args: &[&str],
    xdg_root: &Path,
    rows: u16,
    cols: u16,
    steps: &[(&[u8], &[u8])],
) -> (i32, Vec<u8>) {
    let converted: Vec<PtyStep<'_>> = steps
        .iter()
        .map(|(wait, send)| PtyStep::WaitAndSend { wait, send })
        .collect();
    run_ruvi_pty_steps(args, xdg_root, rows, cols, &converted)
}

#[test]
fn pty_file_tree_dir_launch_toggle_and_open_file() {
    let xdg = tempdir().unwrap();
    let work = tempdir().unwrap();
    fs::write(work.path().join("alpha.txt"), "alpha_body\n").unwrap();
    fs::write(work.path().join("beta.txt"), "beta_body\n").unwrap();

    let (rc, raw_bytes) = run_ruvi_pty(
        &[work.path().to_str().unwrap()],
        xdg.path(),
        20,
        80,
        &[
            // Post-Frame-1 opens the FileTree popup for directory launch.
            (b"beta.txt", b"\\"),
            (b"__IDLE__", b"\\"),
            (b"alpha.txt", b"j\r"),
            (b"beta_body", b":q\r"),
        ],
    );
    assert_eq!(rc, 0);
    let text = String::from_utf8_lossy(&raw_bytes);
    assert!(text.contains("alpha.txt"));
    assert!(text.contains("beta.txt"));
    assert!(text.contains("beta_body"));
}

#[test]
fn pty_file_tree_disabled_in_config_stays_closed() {
    let xdg = tempdir().unwrap();
    let cfg_dir = xdg.path().join("config").join("ruvi");
    fs::create_dir_all(&cfg_dir).unwrap();
    fs::write(cfg_dir.join("config.toml"), "file_tree = false\n").unwrap();
    let work = tempdir().unwrap();
    fs::write(work.path().join("alpha.txt"), "alpha_body\n").unwrap();

    let (rc, raw_bytes) = run_ruvi_pty(
        &[work.path().to_str().unwrap()],
        xdg.path(),
        20,
        80,
        &[(b"\x1b[?2026l", b"\\"), (b"__IDLE__", b":q\r")],
    );
    assert_eq!(rc, 0);
    let text = String::from_utf8_lossy(&raw_bytes);
    assert!(!text.contains("alpha.txt"), "{text:?}");
}

#[test]
fn pty_default_statusline_is_modern_style() {
    let xdg = tempdir().unwrap();
    let cfg_dir = xdg.path().join("config").join("ruvi");
    fs::create_dir_all(&cfg_dir).unwrap();
    fs::write(cfg_dir.join("config.toml"), "have_nerd_font = false\n").unwrap();
    let work = tempdir().unwrap();
    let file = work.path().join("notes.txt");
    fs::write(&file, "alpha\n\tbeta\n").unwrap();

    let (rc, raw_bytes) = run_ruvi_pty(
        &[file.to_str().unwrap()],
        xdg.path(),
        20,
        80,
        &[(b" 1:1 ", b"jA"), (b" I ", b"\x1b"), (b" 2:12", b":q!\r")],
    );
    assert_eq!(rc, 0);
    let text = String::from_utf8_lossy(&raw_bytes);
    assert!(text.contains(" N "), "{text:?}");
    assert!(text.contains("notes.txt"), "{text:?}");
    assert!(text.contains(" text "), "{text:?}");
    assert!(!text.contains("NORMAL"), "{text:?}");
}

#[test]
fn pty_help_opens_split_and_reports_e149() {
    let xdg = tempdir().unwrap();
    let work = tempdir().unwrap();
    let file = work.path().join("main.txt");
    fs::write(&file, "hello world\n").unwrap();

    let (rc, raw_bytes) = run_ruvi_pty(
        &[file.to_str().unwrap()],
        xdg.path(),
        24,
        80,
        &[
            (b"\x1b[?2026l", b":help motions\r"),
            (b"Help:", b":q\r"),
            (b"__IDLE__", b":help no_such_topic_xyz\r"),
            (b"E149:", b":q\r"),
        ],
    );
    assert_eq!(rc, 0);
    let text = String::from_utf8_lossy(&raw_bytes);
    assert!(text.contains("Help:"));
    assert!(text.contains("E149:"));
}

#[test]
fn pty_confirm_prompt_discard_cancel_and_cquit_exit_code() {
    let xdg = tempdir().unwrap();
    let work = tempdir().unwrap();
    let file = work.path().join("notes.txt");
    fs::write(&file, "original\n").unwrap();

    // Test cancel ('c') followed by discard ('d') -> exits 0, disk untouched.
    let (rc, raw_bytes) = run_ruvi_pty(
        &[file.to_str().unwrap()],
        xdg.path(),
        20,
        80,
        &[
            (b"\x1b[?2026l", b"iadded_\x1b"),
            (b"NORMAL", b":confirm q\r"),
            (b"[D]iscard", b"c"),
            (b"__IDLE__", b":confirm q\r"),
            (b"[D]iscard", b"d"),
        ],
    );
    assert_eq!(rc, 0);
    let text = String::from_utf8_lossy(&raw_bytes);
    assert!(text.contains("Save") && text.contains("changes") && text.contains("[D]iscard"));
    assert_eq!(fs::read_to_string(&file).unwrap(), "original\n");

    // Test `:cq` on dirty buffer -> exits 1, disk untouched.
    let (rc_cq, _) = run_ruvi_pty(
        &[file.to_str().unwrap()],
        xdg.path(),
        20,
        80,
        &[(b"\x1b[?2026l", b"iunsaved_\x1b"), (b"NORMAL", b":cq\r")],
    );
    assert_eq!(rc_cq, 1);
    assert_eq!(fs::read_to_string(&file).unwrap(), "original\n");
}

#[test]
fn pty_search_and_substitute_inccommand_split() {
    let xdg = tempdir().unwrap();
    let work = tempdir().unwrap();
    let file = work.path().join("replace.txt");
    fs::write(&file, "foo one\nfoo two\n").unwrap();

    let (rc, raw_bytes) = run_ruvi_pty(
        &[file.to_str().unwrap()],
        xdg.path(),
        24,
        80,
        &[
            (b"\x1b[?2026l", b"/two\r"),
            (b"__IDLE__", b":%s/foo/bar/g"),
            (b":substitute preview", b"\r"),
            (b"ubstitutions", b":wq\r"),
        ],
    );
    assert_eq!(rc, 0);
    let text = String::from_utf8_lossy(&raw_bytes);
    assert!(text.contains(":substitute preview"));
    assert_eq!(fs::read_to_string(&file).unwrap(), "bar one\nbar two\n");
}

#[test]
fn pty_watcher_theme_hot_reload() {
    let xdg = tempdir().unwrap();
    let cfg_dir = xdg.path().join("config").join("ruvi");
    let themes_dir = cfg_dir.join("themes");
    fs::create_dir_all(&themes_dir).unwrap();

    fs::write(
        cfg_dir.join("config.toml"),
        "theme = \"live\"\n[statusline]\nstyle = \"classic\"\n",
    )
    .unwrap();
    let theme_path = themes_dir.join("live.toml");
    fs::write(
        &theme_path,
        "inherits = \"catppuccin-mocha\"\nvisual_bg = \"#112233\"\n",
    )
    .unwrap();

    let work = tempdir().unwrap();
    let file = work.path().join("sample.txt");
    fs::write(&file, "abcdef\n").unwrap();

    let (rc, raw_bytes) = run_ruvi_pty_steps(
        &[file.to_str().unwrap()],
        xdg.path(),
        16,
        80,
        &[
            PtyStep::WaitAndSend {
                wait: b"\x1b[?2026l",
                send: b"vll",
            },
            PtyStep::WaitAndSend {
                wait: b"\x1b[48;2;17;34;51m",
                send: b"",
            },
            // Ensure post-Frame-1 watcher is active before updating theme file.
            PtyStep::SleepMs(150),
            PtyStep::WriteFile {
                path: &theme_path,
                content: "inherits = \"catppuccin-mocha\"\nvisual_bg = \"#FE12AB\"\n",
            },
            PtyStep::WaitAndSend {
                wait: b"\x1b[48;2;254;18;171m",
                send: b"\x1b",
            },
            PtyStep::WaitAndSend {
                wait: b"NORM",
                send: b":q\r",
            },
        ],
    );
    assert_eq!(rc, 0);
    let text = String::from_utf8_lossy(&raw_bytes);
    assert!(text.contains("\x1b[48;2;17;34;51m"));
    assert!(text.contains("\x1b[48;2;254;18;171m"));
}

#[test]
fn pty_watcher_autoread_clean_reload_and_dirty_warning() {
    let xdg = tempdir().unwrap();
    let work = tempdir().unwrap();
    let file = work.path().join("watched.txt");
    fs::write(&file, "initial_disk\n").unwrap();

    let (rc, raw_bytes) = run_ruvi_pty_steps(
        &[file.to_str().unwrap()],
        xdg.path(),
        16,
        80,
        &[
            PtyStep::WaitAndSend {
                wait: b"\x1b[?2026l",
                send: b"",
            },
            // Wait for post-Frame-1 FileWatcher setup.
            PtyStep::SleepMs(150),
            PtyStep::WriteFile {
                path: &file,
                content: "updated_from_disk\n",
            },
            // Clean buffer reloads automatically.
            PtyStep::WaitAndSend {
                wait: b"Reloaded",
                send: b"idirty_\x1b",
            },
            PtyStep::WaitAndSend {
                wait: b"NORMAL",
                send: b"",
            },
            PtyStep::WriteFile {
                path: &file,
                content: "second_external\n",
            },
            // Dirty buffer emits WARN without clobbering unsaved edits.
            PtyStep::WaitAndSend {
                wait: b"WARN:",
                send: b":q!\r",
            },
        ],
    );
    assert_eq!(rc, 0);
    let text = String::from_utf8_lossy(&raw_bytes);
    assert!(text.contains("Reloaded"));
    assert!(text.contains("updated") && text.contains("from_disk"));
    assert!(text.contains("WARN:"));
}

#[test]
fn pty_persistence_undofile_and_state_across_runs() {
    let xdg = tempdir().unwrap();
    let work = tempdir().unwrap();
    let file = work.path().join("persist.txt");
    fs::write(&file, "line1\n").unwrap();

    // Session 1: append "_added", save & quit.
    let (rc1, _) = run_ruvi_pty(
        &[file.to_str().unwrap()],
        xdg.path(),
        16,
        80,
        &[(b"\x1b[?2026l", b"A_added\x1b"), (b"NORMAL", b":wq\r")],
    );
    assert_eq!(rc1, 0);
    assert_eq!(fs::read_to_string(&file).unwrap(), "line1_added\n");

    let state_bin = xdg.path().join("data").join("ruvi").join("state.bin");
    let undo_dir = xdg.path().join("data").join("ruvi").join("undo");
    assert!(state_bin.is_file(), "expected state.bin to be persisted");
    assert!(
        fs::read_dir(&undo_dir)
            .unwrap()
            .filter_map(Result::ok)
            .any(|e| PathBuf::from(e.file_name())
                .extension()
                .and_then(|s| s.to_str())
                == Some("undo")),
        "expected an .undo file in {}",
        undo_dir.display()
    );

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&state_bin).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }

    // Session 2: reopen same file with same XDG_DATA_HOME, press `u` to undo Session 1's edit.
    let (rc2, _) = run_ruvi_pty(
        &[file.to_str().unwrap()],
        xdg.path(),
        16,
        80,
        &[(b"\x1b[?2026l", b"u"), (b"__IDLE__", b":wq\r")],
    );
    assert_eq!(rc2, 0);
    assert_eq!(fs::read_to_string(&file).unwrap(), "line1\n");
}
