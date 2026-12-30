#![forbid(unsafe_code)]
//! Black-box CLI, non-TTY guard, piped-stdin, PTY rendering, Ex-command, and
//! XDG config/theme/permissions integration tests for `ruvi`.

#[path = "../../test-support/needs.rs"]
mod needs;

use needs::Need;
use std::fs;
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};

use tempfile::tempdir;

#[expect(
    dead_code,
    reason = "each PTY test binary uses a subset of pty_support"
)]
mod pty_support;

use pty_support::{CLASSIC_V6_CONFIG, PtyOptions, PtyRunOutput, SettleMode, run_pty_pairs};

const RUVI_BIN: &str = env!("CARGO_BIN_EXE_ruvi");

/// Runs `ruvi` in a terminal of 80 columns and 24 rows: see [`run_ruvi_in_sized_pty`].
fn run_ruvi_in_pty(
    args: &[&str],
    xdg_root: &Path,
    stdin_pipe: Option<&[u8]>,
    interactions: &[(&[u8], &[u8])],
) -> PtyRunOutput {
    run_ruvi_in_sized_pty((80, 24), args, xdg_root, stdin_pipe, interactions)
}

/// Runs `ruvi` under a real PTY of `(cols, rows)`.
fn run_ruvi_in_sized_pty(
    (cols, rows): (u16, u16),
    args: &[&str],
    xdg_root: &Path,
    stdin_pipe: Option<&[u8]>,
    interactions: &[(&[u8], &[u8])],
) -> PtyRunOutput {
    let options = PtyOptions {
        rows,
        cols,
        default_config: CLASSIC_V6_CONFIG,
        stdin_pipe,
        settle: SettleMode::None,
    };
    run_pty_pairs(args, xdg_root, &options, interactions)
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
    if !needs::available(&[Need::Terminal]) {
        return;
    }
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
    if !needs::available(&[Need::Terminal]) {
        return;
    }
    let xdg = tempdir().unwrap();
    let config = xdg.path().join("config").join("ruvi").join("config.toml");
    std::fs::create_dir_all(config.parent().unwrap()).unwrap();
    std::fs::write(
        &config,
        "config_version = 2\nfoldcolumn = false\nhave_nerd_font = false\n[statusline]\nstyle = \"classic\"\n",
    )
    .unwrap();
    // 120 columns, so the whole `<leader>` list fits in the four rows.
    let res = run_ruvi_in_sized_pty(
        (120, 24),
        &[],
        xdg.path(),
        None,
        &[
            (b"\x1b[?2026l", b" "),
            (b"Toggle [Z]fold", b"u"),
            // A key of the `u` group (frames are cell diffs, so wait on new text).
            (b"wrap", b"\x1b"),
            (b"NORMAL", b":q\r"),
        ],
    );
    assert_eq!(res.exit_code, 0);
    let text = String::from_utf8_lossy(&res.pty_bytes);
    assert!(text.contains("+[U]I toggle"), "{text:?}");
    assert!(text.contains("Esc"), "{text:?}");
}

#[test]
fn pty_piped_stdin_with_non_utf8_opens_readonly_and_force_quits() {
    if !needs::available(&[Need::Terminal]) {
        return;
    }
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
fn pty_dirty_quit_asks_and_cquit_exits_with_code_1() {
    if !needs::available(&[Need::Terminal]) {
        return;
    }
    let xdg = tempdir().unwrap();
    let res = run_ruvi_in_pty(
        &[],
        xdg.path(),
        None,
        &[
            (b"\x1b[?2026l", b"ix"),
            (b"[+]", b"\x1b"),
            (b"NORMAL", b":q\r"),
            (b"Save changes?", b"\x1b"),
            // The cursor is back in the text only once <Esc> closed the
            // question. Any other redraw, such as a progress spinner, would
            // send `:` too early, as part of the same escape.
            (b"\x1b[1;7H\x1b[?25h", b":cq\r"),
        ],
    );
    assert_eq!(res.exit_code, 1);
}

#[test]
fn pty_cli_file_line_col_plus_line_and_literal_colon_filename() {
    if !needs::available(&[Need::Terminal]) {
        return;
    }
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
    if !needs::available(&[Need::Terminal]) {
        return;
    }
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
    if !needs::available(&[Need::Terminal]) {
        return;
    }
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

/// A serial line, for example, reports no size.
#[test]
fn pty_without_a_size_still_opens() {
    if !needs::available(&[Need::Terminal]) {
        return;
    }
    let xdg = tempdir().unwrap();
    let res = run_ruvi_in_sized_pty((0, 0), &[], xdg.path(), None, &[(b"NORMAL", b":q\r")]);
    assert_eq!(res.exit_code, 0);
}

/// Regression: a late reply to a color query was typed into the open file.
#[test]
fn pty_reply_of_the_terminal_is_not_typed() {
    if !needs::available(&[Need::Terminal]) {
        return;
    }
    let xdg = tempdir().unwrap();
    let work = tempdir().unwrap();
    let f = work.path().join("reply.txt");
    fs::write(&f, "line1\n").unwrap();
    let res = run_ruvi_in_pty(
        &[f.to_str().unwrap()],
        xdg.path(),
        None,
        &[
            (b"\x1b[?2026l", b"i"),
            (b"INSERT", b"\x1b]11;rgb:1e1e/1e1e/2e2e\x07X\x1b"),
            (b"NORMAL", b":wq\r"),
        ],
    );
    assert_eq!(res.exit_code, 0);
    assert_eq!(fs::read_to_string(&f).unwrap(), "Xline1\n");
}
