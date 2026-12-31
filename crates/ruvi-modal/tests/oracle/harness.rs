use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

use ruvi_core::editor::{BufferId, EditorState};
use ruvi_modal::ex_run::{PROGRAM_START_COMMAND, ProgramEnd, ProgramOutput};
use ruvi_modal::{DispatchOutcome, KeySequence, ModalEngine, ModalError, ScopeContext};

/// RAII temporary directory isolated from the repository root.
pub struct TempOracleDir {
    path: PathBuf,
}

impl TempOracleDir {
    pub fn new(prefix: &str) -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(1);
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "ruvi_modal_oracle_{prefix}_{}_{id}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create oracle tempdir");
        Self { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempOracleDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditorOutcomeSnapshot {
    pub text: String,
    pub row: usize,
    pub byte_col: usize,
    pub mode: &'static str,
}

/// Returns `true` when `RUVI_VIM_ORACLE=1` is active in the environment.
pub fn oracle_enabled() -> bool {
    std::env::var("RUVI_VIM_ORACLE").as_deref() == Ok("1")
}

/// Executes `keys` (Vim notation) inside `ruvi-modal` against `initial_text`.
pub fn run_ruvi(
    initial_text: &str,
    keys: &str,
) -> (
    EditorOutcomeSnapshot,
    Result<DispatchOutcome, ModalError>,
    bool,
) {
    run_ruvi_with_folds(initial_text, &[], keys)
}

/// The two files whose lines are `lines` (joined by `\n`, as Neovim's buffer
/// holds them): one that ends with a line break, and one that does not. A last
/// empty line only exists in a file that ends with a break.
fn files_with_lines(lines: &str) -> Vec<String> {
    let with_break = format!("{lines}\n");
    if lines.ends_with('\n') {
        vec![with_break]
    } else {
        vec![lines.to_owned(), with_break]
    }
}

/// The lines of `editor`'s active buffer, joined by `\n` as Neovim's are.
fn lines_of(editor: &EditorState) -> String {
    let buf = editor.active_buffer();
    buf.rope().slice(..buf.text_end().0).to_string()
}

/// Like [`run_ruvi`], with closed folds `(start_row, end_row)` (0-based) made first.
pub fn run_ruvi_with_folds(
    initial_text: &str,
    folds: &[(usize, usize)],
    keys: &str,
) -> (
    EditorOutcomeSnapshot,
    Result<DispatchOutcome, ModalError>,
    bool,
) {
    run_ruvi_prepared(initial_text, keys, |_, editor| {
        for &(start, end) in folds {
            editor.close_fold_range(start, end);
        }
    })
}

/// Like [`run_ruvi`], after `prepare`. Runs on every file that has these
/// lines ([`files_with_lines`]); all must end the same.
pub fn run_ruvi_prepared(
    initial_text: &str,
    keys: &str,
    prepare: impl Fn(&mut ModalEngine, &mut EditorState),
) -> (
    EditorOutcomeSnapshot,
    Result<DispatchOutcome, ModalError>,
    bool,
) {
    let mut results = files_with_lines(initial_text).into_iter().map(|file| {
        let mut engine = ModalEngine::new();
        let mut editor = EditorState::new();
        editor.open_text(&file, None);
        prepare(&mut engine, &mut editor);
        let ctx = ScopeContext::new(BufferId(1));

        let seq = KeySequence::parse(keys).expect("valid Vim key notation");
        let mut last_outcome = Ok(DispatchOutcome::Continue);
        for &kp in seq.as_slice() {
            let actions = engine.handle_key(kp, &ctx);
            for action in actions {
                last_outcome = engine.execute_action(action, &mut editor);
                if matches!(
                    &last_outcome,
                    Ok(DispatchOutcome::Custom(id)) if id.as_str() == PROGRAM_START_COMMAND
                ) {
                    let mut pending = engine
                        .take_pending_program()
                        .expect("PROGRAM_START_COMMAND must park a PendingProgram");
                    let input = pending.take_input();
                    let result = run_sh(pending.command(), input);
                    last_outcome = engine.finish_program(pending, result, &mut editor);
                }
            }
        }

        let (buf_row, byte_col) = editor.cursor_row_byte_col();
        let snap = EditorOutcomeSnapshot {
            text: lines_of(&editor),
            row: buf_row.0,
            byte_col,
            mode: engine.mode().label(),
        };
        (snap, last_outcome, editor.any_dirty())
    });
    let first = results.next().expect("a file");
    for (snap, _, _) in results {
        assert_eq!(
            first.0, snap,
            "{keys:?} on {initial_text:?}: without a last line break (left) and with one"
        );
    }
    first
}

/// Runs headless Neovim (`nvim --headless --clean -u NONE -i NONE -n`) completely
/// isolated in a temporary directory so no `nvim.log` or state ever touches the repo.
pub fn run_nvim(initial_text: &str, keys: &str) -> EditorOutcomeSnapshot {
    run_nvim_with_folds(initial_text, &[], keys)
}

/// Runs programs as the Neovim of the oracle does, with `sh`.
fn run_sh(command: &str, input: Option<String>) -> Result<ProgramOutput, String> {
    let mut child = Command::new("sh")
        .args(["-c", command])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|err| err.to_string())?;
    // A program such as `true` ends without reading.
    let mut stdin = child.stdin.take().expect("piped");
    let _ = stdin.write_all(input.unwrap_or_default().as_bytes());
    drop(stdin);
    let output = child.wait_with_output().map_err(|err| err.to_string())?;
    Ok(ProgramOutput {
        printed: output.stdout,
        ended: ProgramEnd::Code(output.status.code().unwrap_or(-1)),
    })
}

/// Like [`run_nvim`], with closed manual folds `(start_row, end_row)` (0-based)
/// made first, innermost first.
pub fn run_nvim_with_folds(
    initial_text: &str,
    folds: &[(usize, usize)],
    keys: &str,
) -> EditorOutcomeSnapshot {
    let mut folds = folds.to_vec();
    folds.sort_by_key(|&(s, e)| e - s);
    let fold_cmds: String = folds
        .iter()
        .map(|&(s, e)| format!("vim.cmd('{},{}fold')\n", s + 1, e + 1))
        .collect();
    let dir = TempOracleDir::new("nvim");
    let init_path = dir.path().join("init.txt");
    let keys_path = dir.path().join("keys.txt");
    let out_path = dir.path().join("out.txt");
    let lua_path = dir.path().join("oracle.lua");
    let log_path = dir.path().join("nvim.log");

    fs::write(&init_path, initial_text).expect("write init.txt");
    fs::write(&keys_path, keys).expect("write keys.txt");

    let lua_script = format!(
        r#"
vim.o.swapfile = false
local function read_all(p)
  local f = assert(io.open(p, "rb"))
  local d = f:read("*a")
  f:close()
  return d
end
local init_raw = read_all({init_q:?})
local keys_raw = read_all({keys_q:?})
local init_lines = vim.split(init_raw, "\n", {{ plain = true }})
vim.api.nvim_buf_set_lines(0, 0, -1, false, init_lines)
vim.api.nvim_win_set_cursor(0, {{1, 0}})
vim.o.foldmethod = "manual"
{fold_cmds}
local termcodes = vim.api.nvim_replace_termcodes(keys_raw, true, true, true)
vim.api.nvim_feedkeys(termcodes, "tx", false)

local out_lines = vim.api.nvim_buf_get_lines(0, 0, -1, false)
local out_text = table.concat(out_lines, "\n")
local cur = vim.api.nvim_win_get_cursor(0)
local raw_mode = vim.api.nvim_get_mode().mode
local mode_label = "OTHER:" .. raw_mode
if raw_mode:sub(1, 1) == "n" then
  mode_label = "NORMAL"
elseif raw_mode:sub(1, 1) == "i" then
  mode_label = "INSERT"
elseif raw_mode:sub(1, 1) == "c" then
  mode_label = "COMMAND"
end

local out_f = assert(io.open({out_q:?}, "wb"))
out_f:write(string.format("%d\n%d\n%s\n%s", cur[1] - 1, cur[2], mode_label, out_text))
out_f:close()
"#,
        init_q = init_path.to_string_lossy().into_owned(),
        keys_q = keys_path.to_string_lossy().into_owned(),
        out_q = out_path.to_string_lossy().into_owned(),
    );
    fs::write(&lua_path, lua_script).expect("write oracle.lua");

    let output = Command::new("nvim")
        .args(["--headless", "--clean", "-u", "NONE", "-i", "NONE", "-n"])
        .arg("-c")
        .arg(format!("luafile {}", lua_path.display()))
        .arg("-c")
        .arg("qa!")
        .current_dir(dir.path())
        .env("NVIM_LOG_FILE", &log_path)
        .env("SHELL", "/bin/sh")
        .env("XDG_STATE_HOME", dir.path())
        .env("XDG_DATA_HOME", dir.path())
        .env("XDG_CONFIG_HOME", dir.path())
        .env("XDG_CACHE_HOME", dir.path())
        .output()
        .expect("spawn headless nvim");

    assert!(
        output.status.success(),
        "nvim exited with {}: stdout={:?} stderr={:?}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    let raw = fs::read_to_string(&out_path).expect("read nvim out.txt");
    let mut parts = raw.splitn(4, '\n');
    let row: usize = parts.next().expect("row").parse().expect("parse row");
    let byte_col: usize = parts.next().expect("col").parse().expect("parse byte_col");
    let mode_owned = parts.next().expect("mode").to_owned();
    let text = parts.next().unwrap_or("").to_owned();

    let mode: &'static str = match mode_owned.as_str() {
        "NORMAL" => "NORMAL",
        "INSERT" => "INSERT",
        "COMMAND" => "COMMAND",
        _ => Box::leak(mode_owned.into_boxed_str()),
    };

    EditorOutcomeSnapshot {
        text,
        row,
        byte_col,
        mode,
    }
}

/// Name, lines, keys, lines after, row, column. All end in Normal mode.
pub type Case = (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    usize,
    usize,
);

/// Tells every difference at once: only CI has the Neovim to compare with.
pub fn assert_cases(cases: &[Case]) {
    let mut failures = Vec::new();
    for &(name, lines, keys, want, row, col) in cases {
        let want = EditorOutcomeSnapshot {
            text: want.to_owned(),
            row,
            byte_col: col,
            mode: "NORMAL",
        };
        let (ruvi, _, _) = run_ruvi(lines, keys);
        if ruvi != want {
            failures.push(format!("{name}: want {want:?}\n  ruvi {ruvi:?}"));
        }
        if oracle_enabled() {
            let nvim = run_nvim(lines, keys);
            if nvim != want {
                failures.push(format!("{name}: want {want:?}\n  nvim {nvim:?}"));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Runs `ruvi-modal` deterministically against expected values AND, when `RUVI_VIM_ORACLE=1`,
/// asserts exact parity with headless Neovim (`text`, 0-based `row`, 0-based `byte_col`, `mode`).
pub fn assert_matches_oracle(
    case_name: &str,
    initial_text: &str,
    keys: &str,
    expected_text: &str,
    expected_row: usize,
    expected_byte_col: usize,
    expected_mode: &'static str,
) {
    assert_folds_match_oracle(
        case_name,
        initial_text,
        &[],
        keys,
        expected_text,
        expected_row,
        expected_byte_col,
        expected_mode,
    );
}

/// [`assert_matches_oracle`] with closed folds `(start_row, end_row)` made before `keys`.
#[expect(
    clippy::too_many_arguments,
    reason = "test assertion helper mirrors assert_matches_oracle plus fold specs"
)]
pub fn assert_folds_match_oracle(
    case_name: &str,
    initial_text: &str,
    folds: &[(usize, usize)],
    keys: &str,
    expected_text: &str,
    expected_row: usize,
    expected_byte_col: usize,
    expected_mode: &'static str,
) {
    let (ruvi, _, _) = run_ruvi_with_folds(initial_text, folds, keys);
    let expected = EditorOutcomeSnapshot {
        text: expected_text.to_owned(),
        row: expected_row,
        byte_col: expected_byte_col,
        mode: expected_mode,
    };
    assert_eq!(
        ruvi, expected,
        "[{case_name}] ruvi-modal mismatch for keys={keys:?} on initial={initial_text:?}"
    );

    if oracle_enabled() {
        let nvim = run_nvim_with_folds(initial_text, folds, keys);
        assert_eq!(
            ruvi, nvim,
            "[{case_name}] ruvi-modal vs Neovim oracle mismatch for keys={keys:?} on initial={initial_text:?}"
        );
    }
}

/// Spawns headless Neovim on a file with Ex commands (`:w`, `:q`, `:q!`, `:wq`, `:cq`)
/// and returns `(exit_code, final_file_content)`.
pub fn run_nvim_ex_on_file(initial_file_text: &str, keys: &str) -> (Option<i32>, String) {
    let dir = TempOracleDir::new("nvim_ex");
    let target = dir.path().join("target.txt");
    let keys_path = dir.path().join("keys.txt");
    let lua_path = dir.path().join("ex.lua");
    let log_path = dir.path().join("nvim.log");

    fs::write(&target, initial_file_text).expect("write target.txt");
    fs::write(&keys_path, keys).expect("write keys.txt");

    // Ensure nofixeol so saved file matches initial bytes without auto-added trailing newline
    let lua_script = format!(
        r#"
vim.o.swapfile = false
vim.bo.fixendofline = false
local f = assert(io.open({keys_q:?}, "rb"))
local keys_raw = f:read("*a")
f:close()
local termcodes = vim.api.nvim_replace_termcodes(keys_raw, true, false, true)
vim.api.nvim_feedkeys(termcodes, "tx", false)
"#,
        keys_q = keys_path.to_string_lossy().into_owned(),
    );
    fs::write(&lua_path, lua_script).expect("write ex.lua");

    let output = Command::new("nvim")
        .args(["--headless", "--clean", "-u", "NONE", "-i", "NONE", "-n"])
        .arg(&target)
        .arg("-c")
        .arg(format!("luafile {}", lua_path.display()))
        .current_dir(dir.path())
        .env("NVIM_LOG_FILE", &log_path)
        .env("XDG_STATE_HOME", dir.path())
        .env("XDG_DATA_HOME", dir.path())
        .env("XDG_CONFIG_HOME", dir.path())
        .env("XDG_CACHE_HOME", dir.path())
        .output()
        .expect("spawn nvim for ex command");

    let content = fs::read_to_string(&target).expect("read target.txt after nvim");
    (output.status.code(), content)
}
