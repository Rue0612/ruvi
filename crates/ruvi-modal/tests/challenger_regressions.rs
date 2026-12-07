#![forbid(unsafe_code)]
//! Gate 2 empirical challenger boundary and Neovim-differential regression tests for `ruvi-modal`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use ruvi_core::editor::{BufferId, EditorState};
use ruvi_core::io::IoError;
use ruvi_modal::{DispatchOutcome, KeySequence, ModalEngine, ModalError, ScopeContext};

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(prefix: &str) -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(1);
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "ruvi_modal_challenger_{prefix}_{}_{id}",
            std::process::id()
        ));
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Snap {
    text: String,
    row: usize,
    byte_col: usize,
    mode: &'static str,
}

fn oracle_enabled() -> bool {
    std::env::var("RUVI_VIM_ORACLE").as_deref() == Ok("1")
}

fn run_ruvi(initial_text: &str, keys: &str) -> (Snap, Result<DispatchOutcome, ModalError>) {
    let mut engine = ModalEngine::new();
    let mut editor = EditorState::new();
    editor.open_text(initial_text, None);
    let ctx = ScopeContext::new(BufferId(1));

    let seq = KeySequence::parse(keys).expect("valid Vim key notation");
    let mut last_outcome = Ok(DispatchOutcome::Continue);
    for &kp in seq.as_slice() {
        for action in engine.handle_key(kp, &ctx) {
            last_outcome = engine.execute_action(action, &mut editor);
        }
    }

    let (row, byte_col) = editor.cursor_row_byte_col();
    let snap = Snap {
        text: editor.active_buffer().rope().to_string(),
        row: row.0,
        byte_col,
        mode: engine.mode().label(),
    };
    (snap, last_outcome)
}

fn run_nvim(initial_text: &str, keys: &str) -> Snap {
    let dir = TempDir::new("nvim");
    let init_path = dir.path().join("init.txt");
    let keys_path = dir.path().join("keys.txt");
    let out_path = dir.path().join("out.txt");
    let lua_path = dir.path().join("oracle.lua");

    fs::write(&init_path, initial_text).unwrap();
    fs::write(&keys_path, keys).unwrap();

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
local tc = vim.api.nvim_replace_termcodes(keys_raw, true, false, true)
vim.api.nvim_feedkeys(tc, "tx", false)
local out_lines = vim.api.nvim_buf_get_lines(0, 0, -1, false)
local out_text = table.concat(out_lines, "\n")
local cur = vim.api.nvim_win_get_cursor(0)
local raw_mode = vim.api.nvim_get_mode().mode
local mode_label = raw_mode:sub(1, 1) == "n" and "NORMAL" or (raw_mode:sub(1, 1) == "i" and "INSERT" or "OTHER")
local out_f = assert(io.open({out_q:?}, "wb"))
out_f:write(string.format("%d\n%d\n%s\n%s", cur[1] - 1, cur[2], mode_label, out_text))
out_f:close()
"#,
        init_q = init_path.to_string_lossy().into_owned(),
        keys_q = keys_path.to_string_lossy().into_owned(),
        out_q = out_path.to_string_lossy().into_owned(),
    );
    fs::write(&lua_path, lua_script).unwrap();

    let output = Command::new("nvim")
        .args(["--headless", "--clean", "-u", "NONE", "-i", "NONE", "-n"])
        .arg("-c")
        .arg(format!("luafile {}", lua_path.display()))
        .arg("-c")
        .arg("qa!")
        .current_dir(dir.path())
        .env("NVIM_LOG_FILE", "/dev/null")
        .env("XDG_STATE_HOME", dir.path())
        .env("XDG_DATA_HOME", dir.path())
        .env("XDG_CONFIG_HOME", dir.path())
        .env("XDG_CACHE_HOME", dir.path())
        .output()
        .expect("spawn nvim");
    assert!(output.status.success());

    let raw = fs::read_to_string(&out_path).unwrap();
    let mut parts = raw.splitn(4, '\n');
    let row: usize = parts.next().unwrap().parse().unwrap();
    let byte_col: usize = parts.next().unwrap().parse().unwrap();
    let mode_str = parts.next().unwrap();
    let mode = match mode_str {
        "NORMAL" => "NORMAL",
        "INSERT" => "INSERT",
        _ => "OTHER",
    };
    let text = parts.next().unwrap_or("").to_owned();
    Snap {
        text,
        row,
        byte_col,
        mode,
    }
}

fn assert_oracle(
    case: &str,
    init: &str,
    keys: &str,
    exp_text: &str,
    exp_row: usize,
    exp_col: usize,
) {
    let expected = Snap {
        text: exp_text.to_owned(),
        row: exp_row,
        byte_col: exp_col,
        mode: "NORMAL",
    };
    if oracle_enabled() {
        let nvim = run_nvim(init, keys);
        assert_eq!(
            nvim, expected,
            "[{case}] Neovim baseline expectation mismatch"
        );
    }
    let (ruvi, _) = run_ruvi(init, keys);
    assert_eq!(
        ruvi, expected,
        "[{case}] ruvi-modal mismatch vs Neovim for keys={keys:?} on {init:?}"
    );
}

#[test]
fn passing_edge_motions_trailing_ws_blank_lines_and_large_counts() {
    assert_oracle("w_trailing_ws_single", "abc   ", "w", "abc   ", 0, 5);
    assert_oracle("2e_trailing_ws_single", "abc   ", "2e", "abc   ", 0, 5);
    assert_oracle(
        "w_trailing_ws_multiline",
        "abc   \ndef",
        "w",
        "abc   \ndef",
        1,
        0,
    );
    assert_oracle(
        "w_from_ws_only_line",
        "abc\n   \ndef",
        "jw",
        "abc\n   \ndef",
        2,
        0,
    );
    assert_oracle(
        "b_from_ws_only_line",
        "abc\n   \ndef",
        "jb",
        "abc\n   \ndef",
        0,
        0,
    );
    assert_oracle("999_dollar", "abc\ndef\nghi", "999$", "abc\ndef\nghi", 2, 2);
    assert_oracle("999_x", "abc\ndef", "999x", "\ndef", 0, 0);
    assert_oracle("999_gg", "a\nb\nc", "999gg", "a\nb\nc", 2, 0);
    assert_oracle("999_G", "a\nb\nc", "999G", "a\nb\nc", 2, 0);
    assert_oracle("o_tabs", "\tabc", "oX<Esc>", "\tabc\n\tX", 1, 1);
    assert_oracle("O_tabs", "\tabc", "OX<Esc>", "\tX\n\tabc", 0, 1);
    assert_oracle("esc_at_col0", "abc", "i<Esc>", "abc", 0, 0);
    assert_oracle("esc_mid_line", "abcd", "2liX<Esc>", "abXcd", 0, 2);

    // `:w` without path on unnamed [New] buffer returns IoError::NoFileName
    let (_, res) = run_ruvi("", ":w<CR>");
    assert!(matches!(res, Err(ModalError::Io(IoError::NoFileName))));

    // `:w <path>` on unnamed [New] buffer writes cleanly
    let dir = TempDir::new("ex_write");
    let target = dir.path().join("new_buf.txt");
    let cmd = format!("ihello<Esc>:w {}<CR>", target.display());
    let (_, res_named) = run_ruvi("", &cmd);
    assert_eq!(res_named.unwrap(), DispatchOutcome::Continue);
    assert_eq!(fs::read_to_string(&target).unwrap(), "hello");
}

/// Regression test: Neovim strips auto-inserted leading indentation when exiting
/// Insert mode immediately after `o`, `O`, or `<CR>` without typing on the new line,
/// while preserving indentation once the user types on the line (including `ox<BS><Esc>`
/// and `o   <Esc>`).
#[test]
fn o_and_big_o_and_cr_strip_autoindent_on_immediate_esc_matching_neovim() {
    assert_oracle("o_esc_no_typing", "  abc", "o<Esc>", "  abc\n", 1, 0);
    assert_oracle("O_esc_no_typing", "  abc", "O<Esc>", "\n  abc", 0, 0);
    assert_oracle("A_cr_esc_no_typing", "  abc", "A<CR><Esc>", "  abc\n", 1, 0);
    assert_oracle(
        "o_cr_esc_no_typing",
        "  abc",
        "o<CR><Esc>",
        "  abc\n\n",
        2,
        0,
    );
    assert_oracle("o_x_bs_esc", "  abc", "ox<BS><Esc>", "  abc\n  ", 1, 1);
    assert_oracle("o_spaces_esc", "  abc", "o   <Esc>", "  abc\n     ", 1, 4);
}

/// Regression test: combining marks (`e\u{0301}`) form a single grapheme cluster in
/// Neovim for `l`, `x`, `$`, `w`, and vertical `curswant`.
#[test]
fn combining_marks_motions_and_x_treat_grapheme_clusters_atomically() {
    assert_oracle("l_combining_mark", "e\u{0301}a", "l", "e\u{0301}a", 0, 3);
    assert_oracle("x_combining_mark", "e\u{0301}a", "x", "a", 0, 0);
    assert_oracle(
        "dollar_combining_mark",
        "ae\u{0301}",
        "$",
        "ae\u{0301}",
        0,
        1,
    );
    assert_oracle(
        "w_combining_mark",
        "cafe\u{0301}s",
        "w",
        "cafe\u{0301}s",
        0,
        6,
    );
    assert_oracle(
        "curswant_comb_down",
        "ae\u{0301}bc\n01234",
        "2lj",
        "ae\u{0301}bc\n01234",
        1,
        2,
    );
    assert_oracle(
        "curswant_comb_into",
        "01234\nae\u{0301}bc",
        "2lj",
        "01234\nae\u{0301}bc",
        1,
        4,
    );
}

/// Regression test: `:x` / `:xit` only writes if the buffer is modified; on an
/// unmodified unnamed buffer it exits cleanly (`DispatchOutcome::Quit`) without
/// failing with `IoError::NoFileName`, while `:x!` force-writes a dirty readonly named buffer.
#[test]
fn ex_xit_on_clean_unnamed_buffer_succeeds_without_writing() {
    let (_, outcome) = run_ruvi("", ":x<CR>");
    assert_eq!(outcome.unwrap(), DispatchOutcome::Quit);

    // Dirty unnamed `:x!` fails with NoFileName (matching Vim E32)
    let (_, res_bang_unnamed) = run_ruvi("", "ia<Esc>:x!<CR>");
    assert!(matches!(
        res_bang_unnamed,
        Err(ModalError::Io(IoError::NoFileName))
    ));

    // Dirty readonly named `:x` refuses ReadOnly; `:x!` writes and quits
    let dir = TempDir::new("ex_xit_ro");
    let path = dir.path().join("ro.txt");
    fs::write(&path, "old").unwrap();

    let mut engine = ModalEngine::new();
    let mut editor = EditorState::new();
    let bid = editor.open_file(&path).unwrap();
    editor.buffer_mut(bid).unwrap().set_readonly(true);
    let ctx = ScopeContext::new(bid);
    for kp in KeySequence::parse("A!<Esc>:x<CR>").unwrap().as_slice() {
        for a in engine.handle_key(*kp, &ctx) {
            let res = engine.execute_action(a, &mut editor);
            if !matches!(res, Err(ModalError::Io(IoError::ReadOnly(_)))) {
                res.unwrap();
            }
        }
    }
    assert_eq!(fs::read_to_string(&path).unwrap(), "old");

    let mut last = DispatchOutcome::Continue;
    for kp in KeySequence::parse(":x!<CR>").unwrap().as_slice() {
        for a in engine.handle_key(*kp, &ctx) {
            last = engine.execute_action(a, &mut editor).unwrap();
        }
    }
    assert_eq!(last, DispatchOutcome::Quit);
    assert_eq!(fs::read_to_string(&path).unwrap(), "old!");
}
