#![forbid(unsafe_code)]
//! Wave 2B end-to-end PTY integration tests covering:
//! - `FileTree` (`ruvi <dir>`, `\` toggle, `<CR>` open)
//! - `:help [topic]` split + `E149:` error
//! - `:confirm q` (the "Save changes?" question) and `:cq` exit code `1`
//! - `/` search + `:%s/.../.../g` `inccommand=split` live preview
//! - `FileWatcher` theme hot-reload + `autoread` clean reload vs dirty `WARN:`
//! - Cross-session `undofile` and `state.bin` persistence under isolated `XDG_DATA_HOME`

#[path = "../../test-support/needs.rs"]
mod needs;

use needs::Need;
use std::fs;
use std::path::{Path, PathBuf};

use tempfile::tempdir;

#[expect(
    dead_code,
    reason = "each PTY test binary uses a subset of pty_support"
)]
mod pty_support;

use pty_support::{E2E_V6_CONFIG, PtyOptions, PtyStep, SettleMode, run_pty_pairs, run_pty_steps};

fn run_ruvi_pty_steps(
    args: &[&str],
    xdg_root: &Path,
    rows: u16,
    cols: u16,
    steps: &[PtyStep<'_>],
) -> (i32, Vec<u8>) {
    let options = PtyOptions {
        rows,
        cols,
        default_config: E2E_V6_CONFIG,
        stdin_pipe: None,
        settle: SettleMode::DrainQuiet,
    };
    let output = run_pty_steps(args, xdg_root, &options, steps);
    (output.exit_code, output.pty_bytes)
}

fn run_ruvi_pty(
    args: &[&str],
    xdg_root: &Path,
    rows: u16,
    cols: u16,
    steps: &[(&[u8], &[u8])],
) -> (i32, Vec<u8>) {
    let options = PtyOptions {
        rows,
        cols,
        default_config: E2E_V6_CONFIG,
        stdin_pipe: None,
        settle: SettleMode::DrainQuiet,
    };
    let output = run_pty_pairs(args, xdg_root, &options, steps);
    (output.exit_code, output.pty_bytes)
}

#[test]
fn pty_file_tree_dir_launch_toggle_and_open_file() {
    if !needs::available(&[Need::Terminal]) {
        return;
    }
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
            // Not its first letter: the cursor is on it, in a color of its own.
            (b"lpha.txt", b"j\r"),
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
    if !needs::available(&[Need::Terminal]) {
        return;
    }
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
    if !needs::available(&[Need::Terminal]) {
        return;
    }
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
    if !needs::available(&[Need::Terminal]) {
        return;
    }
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
    if !needs::available(&[Need::Terminal]) {
        return;
    }
    let xdg = tempdir().unwrap();
    let work = tempdir().unwrap();
    let file = work.path().join("notes.txt");
    fs::write(&file, "original\n").unwrap();

    // Test cancel ('c') followed by discarding (down from Save) -> exits 0, disk untouched.
    let (rc, raw_bytes) = run_ruvi_pty(
        &[file.to_str().unwrap()],
        xdg.path(),
        20,
        80,
        &[
            (b"\x1b[?2026l", b"iadded_\x1b"),
            (b"NORMAL", b":confirm q\r"),
            (b"without", b"c"),
            (b"__IDLE__", b":confirm q\r"),
            (b"without", b"j\r"),
        ],
    );
    assert_eq!(rc, 0);
    let text = String::from_utf8_lossy(&raw_bytes);
    assert!(text.contains("Save changes?") && text.contains("Close without saving"));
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
    if !needs::available(&[Need::Terminal]) {
        return;
    }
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
            (b"Preview", b"\r"),
            (b"ubstitutions", b":wq\r"),
        ],
    );
    assert_eq!(rc, 0);
    let text = String::from_utf8_lossy(&raw_bytes);
    assert!(text.contains("Preview"));
    assert_eq!(fs::read_to_string(&file).unwrap(), "bar one\nbar two\n");
}

#[test]
fn pty_watcher_theme_hot_reload() {
    if !needs::available(&[Need::Terminal]) {
        return;
    }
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
    if !needs::available(&[Need::Terminal]) {
        return;
    }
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
    if !needs::available(&[Need::Terminal]) {
        return;
    }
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
