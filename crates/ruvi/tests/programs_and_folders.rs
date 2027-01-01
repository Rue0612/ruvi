#![forbid(unsafe_code)]
//! `:!`, `!{motion}`, `:w !` and `:cd` in a real terminal (decision 0105).

#[path = "../../test-support/needs.rs"]
mod needs;

use needs::Need;
use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::process::Command;

use tempfile::tempdir;

#[expect(
    dead_code,
    reason = "each PTY test binary uses a subset of pty_support"
)]
mod pty_support;

use pty_support::{E2E_V6_CONFIG, PtyOptions, PtyStep, SettleMode, run_program_steps};

/// Starts Ruvi in a folder and with an environment of the test's own.
const RUVI_BIN: &str = "env";
const RUVI: &str = env!("CARGO_BIN_EXE_ruvi");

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
    let output = run_program_steps(RUVI_BIN, args, xdg_root, &options, steps);
    (output.exit_code, output.pty_bytes)
}

fn run_ruvi_pty(
    args: &[&str],
    xdg_root: &Path,
    rows: u16,
    cols: u16,
    steps: &[(&[u8], &[u8])],
) -> (i32, Vec<u8>) {
    let steps: Vec<PtyStep<'_>> = steps
        .iter()
        .map(|&(wait, send)| PtyStep::WaitAndSend { wait, send })
        .collect();
    run_ruvi_pty_steps(args, xdg_root, rows, cols, &steps)
}

/// Runs Ruvi in `dir` with `args` and returns what it drew.
fn ruvi_in(dir: &Path, xdg: &Path, path: &str, args: &[&str], steps: &[(&[u8], &[u8])]) -> String {
    let dir = format!("--chdir={}", dir.display());
    let path = format!("PATH={path}");
    let mut all = vec![dir.as_str(), "SHELL=/bin/sh", path.as_str(), RUVI];
    all.extend(args);
    let (code, drawn) = run_ruvi_pty(&all, xdg, 24, 100, steps);
    let drawn = String::from_utf8_lossy(&drawn).into_owned();
    assert_eq!(code, 0, "{drawn:?}");
    drawn
}

fn system_path() -> String {
    std::env::var("PATH").unwrap_or_default()
}

#[test]
fn programs_filter_lines_show_their_output_and_stop_with_ctrl_c() {
    if !needs::available(&[Need::Terminal]) {
        return;
    }
    let (xdg, work) = (tempdir().unwrap(), tempdir().unwrap());
    let file = work.path().join("a.txt");
    fs::write(&file, "pear\napple\n").unwrap();
    let folder = work.path().canonicalize().unwrap();
    // The first folder of its path, as `tr` below writes it.
    let first = folder.iter().nth(1).unwrap().to_str().unwrap();
    let folder_read = format!("+{first}");
    let drawn = ruvi_in(
        work.path(),
        xdg.path(),
        &system_path(),
        &["a.txt"],
        &[
            // Keys typed while a program runs are dropped, so each step waits
            // for text that only the program before it writes.
            (b"apple", b":%!sort | tr a-z A-Z\r"),
            (b"PEAR", b":$r !pwd | tr / +\r"),
            (folder_read.as_bytes(), b":w\r"),
            (b"written", b":!printf 'shown\\033[31m'; exit 4\r"),
            (b"ended with code 4", b":q\r"),
            (b"__IDLE__", b":!sleep 1000\r"),
            (b"__IDLE__", b"\x03"),
            (b"Stopped with Ctrl-C", b":!head -c 1 </dev/tty\r"),
            (b"asked for the keyboard", b":q\r"),
        ],
    );
    assert!(drawn.contains("shown"), "{drawn:?}");
    assert!(drawn.contains("<U+001B>"), "{drawn:?}");
    let folder = folder.to_str().unwrap().replace('/', "+");
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        format!("APPLE\nPEAR\n{folder}\n")
    );
}

#[test]
fn lines_go_to_a_program_by_key_and_by_write() {
    if !needs::available(&[Need::Terminal]) {
        return;
    }
    let (xdg, work) = (tempdir().unwrap(), tempdir().unwrap());
    let file = work.path().join("a.txt");
    fs::write(&file, "pear\napple\nfig\n").unwrap();
    ruvi_in(
        work.path(),
        xdg.path(),
        &system_path(),
        &["a.txt"],
        &[
            (b"apple", b"!jsort | tr a-z A-Z\r"),
            (b"PEAR", b":w !tr A-Z a-z >copy; echo copied | tr a-z A-Z\r"),
            (b"COPIED", b":q\r"),
            (b"__IDLE__", b":$r copy\r"),
            (b"3L", b":wq\r"),
        ],
    );
    let copy = fs::read_to_string(work.path().join("copy")).unwrap();
    assert_eq!(copy, "apple\npear\nfig\n");
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        format!("APPLE\nPEAR\nfig\n{copy}")
    );
}

#[test]
fn a_paste_with_line_breaks_runs_nothing() {
    if !needs::available(&[Need::Terminal]) {
        return;
    }
    let (xdg, work) = (tempdir().unwrap(), tempdir().unwrap());
    fs::write(work.path().join("a.txt"), "text\n").unwrap();
    ruvi_in(
        work.path(),
        xdg.path(),
        &system_path(),
        &["a.txt"],
        &[
            (b"text", b":"),
            (b"__IDLE__", b"\x1b[200~!touch ran\r\n!touch ran\n\x1b[201~"),
            (b"ran!touch", b"\x1b"),
            (b"__IDLE__", b":q\r"),
        ],
    );
    assert!(!work.path().join("ran").exists());
}

#[test]
fn open_files_and_the_tree_stay_the_same_after_cd() {
    if !needs::available(&[Need::Terminal]) {
        return;
    }
    let (xdg, work) = (tempdir().unwrap(), tempdir().unwrap());
    let other = tempdir().unwrap();
    fs::create_dir(work.path().join("inner")).unwrap();
    fs::write(work.path().join("inner/deep.txt"), "deep text\n").unwrap();
    fs::write(work.path().join("a.txt"), "here\n").unwrap();
    let cd = format!(":cd {}\r", other.path().display());

    ruvi_in(
        work.path(),
        xdg.path(),
        &system_path(),
        &["a.txt"],
        &[
            (b"here", cd.as_bytes()),
            (b"__IDLE__", b"ichanged \x1b"),
            (b"__IDLE__", b":w\r"),
            (b"written", b":w b.txt\r"),
            // Not the name: letters of the command still on screen are not
            // drawn again, so it may never come in one piece.
            (b"written", b":q\r"),
        ],
    );
    let read = |path: &Path| fs::read_to_string(path).ok();
    let changed = Some("changed here\n".to_owned());
    assert_eq!(read(&work.path().join("a.txt")), changed);
    assert_eq!(read(&other.path().join("a.txt")), None);
    assert_eq!(read(&other.path().join("b.txt")), changed);

    // Opening a folder of the tree reads the disk again.
    let drawn = ruvi_in(
        work.path(),
        xdg.path(),
        &system_path(),
        &["."],
        &[
            // Not its first letter: the cursor is on it, in a color of its own.
            (b"nner", b"\\"),
            (b"__IDLE__", cd.as_bytes()),
            (b"__IDLE__", b"\\"),
            (b"nner", b"\r"),
            (b"deep.txt", b"\\"),
            (b"__IDLE__", b":q\r"),
        ],
    );
    assert!(drawn.contains("deep.txt"));
}

/// A language server starts by itself only in a trusted folder. Going to
/// another one with `:cd` must not make it one.
#[test]
fn cd_does_not_trust_the_folder() {
    if !needs::available(&[Need::Terminal]) {
        return;
    }
    let (xdg, work) = (tempdir().unwrap(), tempdir().unwrap());
    let root = work.path().canonicalize().unwrap();
    let (trusted, other, bin) = (root.join("trusted"), root.join("other"), root.join("bin"));
    for dir in [&trusted, &other] {
        fs::create_dir(dir).unwrap();
        fs::write(dir.join("a.toml"), "name = 1\n").unwrap();
        let init = Command::new("git").args(["init", "-q"]).arg(dir).status();
        assert!(init.unwrap().success());
    }
    // Notes the folders it was started in.
    let started = root.join("started");
    fs::create_dir(&bin).unwrap();
    let server = bin.join("taplo");
    let script = format!("#!/bin/sh\npwd >> '{}'\nsleep 5\n", started.display());
    fs::write(&server, script).unwrap();
    fs::set_permissions(&server, fs::Permissions::from_mode(0o755)).unwrap();
    let data = xdg.path().join("data/ruvi");
    fs::create_dir_all(&data).unwrap();
    let roots = format!("roots = [\"{}\"]\n", trusted.display());
    fs::write(data.join("trusted_roots.toml"), roots).unwrap();

    // The question about trust takes keys at once.
    let config = xdg.path().join("config/ruvi");
    fs::create_dir_all(&config).unwrap();
    let text =
        include_str!("e2e-config.toml").replace("[statusline]", "question_delay = 0\n[statusline]");
    fs::write(config.join("config.toml"), text).unwrap();

    let cd = format!(":cd {}\r", other.display());
    let key = |wait, send| PtyStep::WaitAndSend { wait, send };
    let drawn = ruvi_in_steps(
        &trusted,
        xdg.path(),
        &format!("{}:{}", bin.display(), system_path()),
        &["a.toml"],
        &[
            // `:lspinfo` shows one moment, which can be before the start.
            PtyStep::WaitForFile(&started),
            key(b"__IDLE__", cd.as_bytes()),
            key(b"__IDLE__", b":e a.toml\r"),
            key(b"Trust", b"\x1b"),
            key(b"__IDLE__", b":lspinfo\r"),
            key(other.to_str().unwrap().as_bytes(), b":qa\r"),
        ],
    );
    assert!(drawn.contains("Trust"), "{drawn:?}");
    let started = fs::read_to_string(&started).unwrap_or_default();
    assert_eq!(started, format!("{}\n", trusted.display()));
}

fn ruvi_in_steps(
    dir: &Path,
    xdg: &Path,
    path: &str,
    args: &[&str],
    steps: &[PtyStep<'_>],
) -> String {
    let dir = format!("--chdir={}", dir.display());
    let path = format!("PATH={path}");
    let mut all = vec![dir.as_str(), "SHELL=/bin/sh", path.as_str(), RUVI];
    all.extend(args);
    let (code, drawn) = run_ruvi_pty_steps(&all, xdg, 24, 100, steps);
    let drawn = String::from_utf8_lossy(&drawn).into_owned();
    assert_eq!(code, 0, "{drawn:?}");
    drawn
}

#[test]
fn running_status_and_key_suppression_work_for_bang_filter_and_read() {
    if !needs::available(&[Need::Terminal]) {
        return;
    }
    let (xdg, work) = (tempdir().unwrap(), tempdir().unwrap());
    let file = work.path().join("a.txt");
    let initial = "alpha\nbeta\ngamma\n";
    fs::write(&file, initial).unwrap();

    let drawn = ruvi_in(
        work.path(),
        xdg.path(),
        &system_path(),
        &["a.txt"],
        &[
            // 1. `:!sleep 10`: shows live running status, drops editing keys, stops on Ctrl-C.
            (b"alpha", b":!sleep 10\r"),
            (b"(Ctrl-C", b"ddihello\x1b:q\r"),
            (b"__IDLE__", b"\x03"),
            (b"Stopped with Ctrl-C", b":%!sleep 10\r"),
            // 2. `:%!sleep 10`: shows live running status, drops editing keys, stops on Ctrl-C.
            (b"(Ctrl-C", b"ddihello\x1b:q\r"),
            (b"__IDLE__", b"\x03"),
            (b"Stopped with Ctrl-C", b":r !sleep 10\r"),
            // 3. `:r !sleep 10`: shows live running status, drops editing keys, stops on Ctrl-C.
            (b"(Ctrl-C", b"ddihello\x1b:q\r"),
            (b"__IDLE__", b"\x03"),
            // 4. Short `:!` command: keys typed while running do not replay into Program output.
            (b"Stopped with Ctrl-C", b":!sleep 0.3; echo finished_ok\r"),
            (b"(Ctrl-C", b"dd:q\r"),
            (b"finished_ok", b":q\r"),
            // 5. Save and quit: buffer must be completely untouched.
            (b"__IDLE__", b":wq\r"),
        ],
    );
    assert!(drawn.contains("Running"), "{drawn:?}");
    assert!(drawn.contains("(Ctrl-C"), "{drawn:?}");
    assert!(drawn.contains("stop)"), "{drawn:?}");
    assert!(drawn.contains("finished_ok"), "{drawn:?}");
    assert_eq!(fs::read_to_string(&file).unwrap(), initial);
}

#[test]
fn resizing_the_terminal_while_a_shell_command_runs_redraws_cleanly() {
    if !needs::available(&[Need::Terminal]) {
        return;
    }
    let (xdg, work) = (tempdir().unwrap(), tempdir().unwrap());
    let file = work.path().join("a.txt");
    fs::write(&file, "first line\nsecond line\n").unwrap();

    let drawn = ruvi_in_steps(
        work.path(),
        xdg.path(),
        &system_path(),
        &["a.txt"],
        &[
            PtyStep::WaitAndSend {
                wait: b"first line",
                send: b":!sleep 10\r",
            },
            PtyStep::WaitAndSend {
                wait: b"(Ctrl-C",
                send: b"",
            },
            PtyStep::Resize { rows: 20, cols: 70 },
            PtyStep::WaitAndSend {
                wait: b"__IDLE__",
                send: b"\x03",
            },
            PtyStep::WaitAndSend {
                wait: b"Stopped with Ctrl-C",
                send: b":q\r",
            },
        ],
    );
    assert!(
        drawn.contains("Running !sleep 10 (Ctrl-C to stop)"),
        "resize should redraw full running indicator cleanly: {drawn:?}"
    );
    assert!(drawn.contains("Stopped with Ctrl-C"), "{drawn:?}");
}

/// An empty part of `$PATH` is the current folder. A project nobody trusts
/// does not get to be the system there.
#[test]
fn a_projects_own_git_and_servers_are_not_the_systems() {
    if !needs::available(&[Need::Terminal]) {
        return;
    }
    let (xdg, work) = (tempdir().unwrap(), tempdir().unwrap());
    let git = |args: &[&str]| {
        let mut git = Command::new("git");
        let done = git.arg("-C").arg(work.path()).args(args).output().unwrap();
        assert!(done.status.success(), "{done:?}");
    };
    fs::write(work.path().join("a.txt"), "first\n").unwrap();
    git(&["init", "-q"]);
    git(&["add", "a.txt"]);
    fs::write(work.path().join("a.txt"), "first\nsecond\n").unwrap();
    for name in ["git", "rust-analyzer"] {
        let program = work.path().join(name);
        fs::write(&program, "#!/bin/sh\necho \"$0\" >>ran\n").unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let path = format!(":{}", system_path());

    // The line added since then has its sign, by the system's Git.
    let steps: [(&[u8], &[u8]); 1] = [(b"+", b":q\r")];
    ruvi_in(work.path(), xdg.path(), &path, &["a.txt"], &steps);
    assert!(!work.path().join("ran").exists());

    let mut list = Command::new(RUVI);
    let list = list.arg("--list-servers").current_dir(work.path());
    let list = list.env("PATH", ":/nonexistent").env("HOME", xdg.path());
    let said = list.env("XDG_DATA_HOME", xdg.path()).output().unwrap();
    let said = String::from_utf8_lossy(&said.stdout).into_owned();
    let mut lines = said.lines();
    let server = lines.find(|line| line.trim_start().starts_with("rust_analyzer"));
    assert!(server.unwrap().contains("not installed"), "{said}");
}
