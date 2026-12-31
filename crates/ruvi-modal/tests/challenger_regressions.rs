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

    let mut last_outcome = Ok(DispatchOutcome::Continue);
    for &kp in KeySequence::parse(keys).expect("valid keys").as_slice() {
        for action in engine.handle_key(kp, &ctx) {
            last_outcome = engine.execute_action(action, &mut editor);
        }
    }

    let (row, byte_col) = editor.cursor_row_byte_col();
    let buf = editor.active_buffer();
    let snap = Snap {
        text: buf.rope().slice(..buf.text_end().0).to_string(),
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

/// Checks ruvi against a fixed expectation without asking Neovim, for cases
/// where ruvi intentionally differs from the pinned Neovim version.
fn assert_ruvi_only(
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
    let (ruvi, _) = run_ruvi(init, keys);
    assert_eq!(
        ruvi, expected,
        "[{case}] ruvi-modal mismatch for keys={keys:?} on {init:?}"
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

/// Regression tests for Wave 2A Neovim oracle parity across UTF-8 `f`/`t`/`;`/`,`,
/// `cw`/`cW`/`dw`, `"Ay`/`"Ad` vs `"0`, `gv` `$`, `g;`/`g,`, mark undo, and macro edge cases.
#[test]
#[expect(clippy::too_many_lines, reason = "legacy, see AGENTS.md rule 9")]
fn wave2a_oracle_motions_registers_changelist_marks_and_macros() {
    // f/t/;/, with multi-byte emoji and combining marks
    assert_oracle("t_adjacent_semi", "axbxc", "tx;rZ", "axZxc", 0, 2);
    assert_oracle("f_emoji", "a🦀b🚀c", "f🦀rZ", "aZb🚀c", 0, 1);
    assert_oracle("f_emoji_t", "a🦀b🚀c", "t🚀rZ", "a🦀Z🚀c", 0, 5);
    assert_oracle("f_comb_target", "ae\u{0301}b", "fbrZ", "ae\u{0301}Z", 0, 4);
    assert_oracle("f_comma_rev", "axbxcxd", "fx;,rZ", "aZbxcxd", 0, 1);

    // cw / cW / dw boundary parity
    assert_oracle("cw_leading_ws", "   abc", "cwX<Esc>", "Xabc", 0, 0);
    assert_oracle("dw_leading_ws", "   abc", "dw", "abc", 0, 0);
    assert_oracle("cw_eol_ws", "abc   \ndef", "cwX<Esc>", "X   \ndef", 0, 0);
    assert_oracle("cw_mid_word", "abcdef", "2lcwX<Esc>", "abX", 0, 2);
    assert_oracle(
        "cW_punct_eol",
        "foo.bar   \nbaz",
        "cWX<Esc>",
        "X   \nbaz",
        0,
        0,
    );

    // "Ay / "Ad vs "0 / ""
    assert_oracle(
        "reg_Ay_preserves_0",
        "one\ntwo\nthree",
        "yyj\"ayyj\"AyG\"0pGp",
        "one\ntwo\nthree\none\ntwo\nthree",
        4,
        0,
    );
    assert_oracle(
        "reg_Ad_preserves_0",
        "one\ntwo\nthree",
        "yyj\"add\"AddG\"0pGp",
        "one\none\ntwo\nthree",
        2,
        0,
    );

    // u after InsertGroup EOL, gv $, changelist g;/g,, marks across dd+u
    // Since Neovim 0.13, undo returns the cursor to where it was before the change.
    assert_oracle("u_after_A", "abc", "Adef<Esc>u", "abc", 0, 0);
    assert_oracle(
        "u_after_diw_mid_word",
        "foo bar baz",
        "5|diwu",
        "foo bar baz",
        0,
        4,
    );
    assert_oracle("u_after_d_caret", "  abc def", "$d^u", "  abc def", 0, 8);
    assert_oracle("u_after_a", "abc", "latest<Esc>u", "abc", 0, 1);
    assert_oracle(
        "u_after_dot_A",
        "abc\nxyz",
        "A!<Esc>j0.u",
        "abc!\nxyz",
        1,
        0,
    );
    assert_oracle("u_after_o", "abc", "oXYZ<Esc>u", "abc", 0, 0);
    assert_oracle("u_after_CR", "abc", "A<CR>def<Esc>u", "abc", 0, 0);
    assert_oracle(
        "vblock_gv_dollar",
        "ab\ncdef",
        "<C-v>j$<Esc>gvI!<Esc>",
        "!ab\n!cdef",
        0,
        0,
    );
    assert_oracle(
        "changelist_gsemi",
        "one\ntwo\nthree",
        "ix<Esc>jix<Esc>G0g;",
        "xone\nxtwo\nthree",
        1,
        0,
    );
    assert_oracle(
        "changelist_gsemi2",
        "one\ntwo\nthree",
        "ix<Esc>jix<Esc>G0g;g;",
        "xone\nxtwo\nthree",
        0,
        0,
    );
    assert_oracle(
        "mark_undo_restore_u",
        "one\ntwo\nthree",
        "2jma0ggddu`a",
        "one\ntwo\nthree",
        2,
        0,
    );

    // Literal `q` in `rq` and `mq` inside `qa...q`
    assert_oracle("macro_rq", "abc", "qarq$q@a", "qbq", 0, 2);
    assert_oracle("macro_mq", "abc\ndef", "qamqjyq'q@a", "abc\ndef", 0, 0);

    // Macro switching splits and tabs + aborting mid-count (`5@c` / `5@d`) on error
    let mut engine = ModalEngine::new();
    let mut editor = EditorState::new();
    editor.open_text("first\nsecond", None);
    for &kp in KeySequence::parse("qa:vsplit<CR>ia<Esc><C-w>hq@a")
        .unwrap()
        .as_slice()
    {
        let ctx = ScopeContext::new(editor.active_buffer_id());
        for a in engine.handle_key(kp, &ctx) {
            engine.execute_action(a, &mut editor).unwrap();
        }
    }
    assert_eq!(editor.active_tab_window_count(), 3);

    let mut eng_tab = ModalEngine::new();
    let mut ed_tab = EditorState::new();
    ed_tab.open_text("base", None);
    for &kp in KeySequence::parse("qb:tabnew<CR>ib<Esc>q2@b")
        .unwrap()
        .as_slice()
    {
        let ctx = ScopeContext::new(ed_tab.active_buffer_id());
        for a in eng_tab.handle_key(kp, &ctx) {
            eng_tab.execute_action(a, &mut ed_tab).unwrap();
        }
    }
    assert_eq!(ed_tab.tab_count(), 4);

    let mut eng_err = ModalEngine::new();
    let mut ed_err = EditorState::new();
    ed_err.open_text("one", None);
    for &kp in KeySequence::parse(":split<CR>:split<CR>:split<CR>qc:close<CR>q")
        .unwrap()
        .as_slice()
    {
        let ctx = ScopeContext::new(ed_err.active_buffer_id());
        for a in eng_err.handle_key(kp, &ctx) {
            eng_err.execute_action(a, &mut ed_err).unwrap();
        }
    }
    let mut close_err = None;
    for &kp in KeySequence::parse("5@c").unwrap().as_slice() {
        let ctx = ScopeContext::new(ed_err.active_buffer_id());
        for a in eng_err.handle_key(kp, &ctx) {
            if let Err(e) = eng_err.execute_action(a, &mut ed_err) {
                close_err = Some(e);
            }
        }
    }
    assert_eq!(ed_err.active_tab_window_count(), 1);
    assert!(matches!(close_err, Some(ModalError::CannotCloseLastWindow)));

    let mut eng_dirty = ModalEngine::new();
    let mut ed_dirty = EditorState::new();
    ed_dirty.open_text("one", None);
    let mut dirty_err = None;
    for &kp in KeySequence::parse("ix<Esc>qd:q<CR>q5@d")
        .unwrap()
        .as_slice()
    {
        let ctx = ScopeContext::new(ed_dirty.active_buffer_id());
        for a in eng_dirty.handle_key(kp, &ctx) {
            if let Err(e) = eng_dirty.execute_action(a, &mut ed_dirty) {
                dirty_err = Some(e);
            }
        }
    }
    assert!(matches!(dirty_err, Some(ModalError::DirtyBuffer)));
}

/// Reproducible bug: dot-repeat (`.`) after Visual Block `I`, `A`, or `$A` only inserts
/// on `min_row` and skips `min_row + 1 ..= max_row` because `enter_visual_block_insert`
/// suppresses `BlockInsertSession` creation when `self.replaying_dot == true`.
#[test]
fn bug_vblock_dot_repeat_after_insert_append_and_eol() {
    assert_oracle(
        "vblock_I_dot",
        "aa\nbb\ncc\ndd",
        "<C-v>jI><Esc>2j.",
        ">aa\n>bb\n>cc\n>dd",
        2,
        0,
    );
    assert_oracle(
        "vblock_A_dot",
        "aa\nbb\ncc\ndd",
        "<C-v>jA!<Esc>2j.",
        "a!a\nb!b\nc!c\nd!d",
        2,
        0,
    );
    assert_oracle(
        "vblock_A_eol_dot",
        "a\nbbb\ncc\ndddd",
        "<C-v>j$A!<Esc>2j.",
        "a!\nbbb!\ncc!\ndddd!",
        2,
        0,
    );
}

/// Reproducible bug: Visual Block `c` (`<C-v>...c...<Esc>`) records `max_dcol: geom.min_dcol`
/// (losing `col_span`), emits `VisualRepeatOp::BlockInsert` (failing to delete the block on `.`),
/// and leaves the cursor at `min_dcol` instead of the end of the inserted text.
#[test]
fn bug_vblock_change_cursor_and_dot_repeat() {
    assert_oracle(
        "vblock_c_basic",
        "abcd\nefgh\nijkl",
        "<C-v>jlcXY<Esc>",
        "XYcd\nXYgh\nijkl",
        0,
        1,
    );
    assert_oracle(
        "vblock_c_dot",
        "abcd\nefgh\nijkl\nmnop",
        "<C-v>jlcXY<Esc>2j.",
        "XYcd\nXYgh\niXYl\nmXYp",
        2,
        2,
    );
}

/// Reproducible bug: `delete_block` and `replace_block` do not update `motion_state.curswant`,
/// causing subsequent vertical motion (`2j`) before dot-repeat (`.`) to drift back to the
/// pre-operation Visual column instead of staying at `min_dcol`.
#[test]
fn bug_vblock_d_and_r_leave_stale_curswant_before_dot() {
    assert_oracle(
        "vblock_d_dot",
        "abcd\nefgh\nijkl\nmnop",
        "<C-v>jld2j.",
        "cd\ngh\nkl\nop",
        2,
        0,
    );
    assert_oracle(
        "vblock_r_dot",
        "abcd\nefgh\nijkl\nmnop",
        "<C-v>jlrZ2j.",
        "ZZcd\nZZgh\nZZkl\nZZop",
        2,
        0,
    );
}

/// Reproducible bug: vertical `j`/`k` `curswant` uses grapheme index instead of `DisplayCol`,
/// and `replace_block` replaces wide CJK graphemes with 1 char instead of matching display width.
#[test]
fn bug_cjk_display_col_curswant_and_vblock_cjk() {
    assert_oracle("cjk_l_j", "你a好\nxy你z", "lj", "你a好\nxy你z", 1, 2);
    assert_oracle(
        "vblock_cjk_I",
        "你a好\nxy你z",
        "l<C-v>jI!<Esc>",
        "你!a好\nxy!你z",
        0,
        3,
    );
    assert_oracle(
        "vblock_cjk_r",
        "你a好\nxy你z",
        "<C-v>jlrZ",
        "ZZa好\nZZ你z",
        0,
        0,
    );
}

/// Reproducible bug: Normal `[count]` on `i`/`a`/`I`/`A`/`o`/`O` (`2iX<Esc>`) and override
/// `[count]` on `.` after an Insert session (`iX<Esc>2.`) are ignored (`let _ = n;`).
#[test]
fn bug_insert_session_count_and_dot_override_count() {
    assert_oracle("2i_count_insert", "abc", "2iX<Esc>", "XXabc", 0, 1);
    assert_oracle(
        "dot_override_insert",
        "abc\ndef",
        "iX<Esc>j2.",
        "Xabc\nXXdef",
        1,
        1,
    );
}

/// Follow-up verification of newly fixed paths: counted `o`/`O`/`s`/`a`/`I`/`A`,
/// Visual Block `c` on wide CJK, counted `.` after Visual Block `I`/`A`, wide-char `r`, and tab `curswant`.
#[test]
fn followup_counted_insert_vblock_cjk_and_wide_r() {
    assert_oracle("2a_count", "abc", "2aX<Esc>", "aXXbc", 0, 2);
    assert_oracle("2I_count", "  abc", "2IX<Esc>", "  XXabc", 0, 3);
    assert_oracle("2A_count", "abc", "2AX<Esc>", "abcXX", 0, 4);
    assert_oracle("2o_count", "abc", "2oX<Esc>", "abc\nX\nX", 2, 0);
    assert_oracle("2O_count", "abc", "2OX<Esc>", "X\nX\nabc", 1, 0);
    assert_oracle("2s_count", "abcdef", "2sX<Esc>", "Xcdef", 0, 0);
    assert_oracle(
        "o_2dot",
        "abc\ndef",
        "oX<Esc>j2.",
        "abc\nX\ndef\nX\nX",
        4,
        0,
    );
    assert_oracle(
        "vblock_c_cjk",
        "你a好\nxy你z",
        "<C-v>jcXY<Esc>",
        "XYa好\nXY你z",
        0,
        1,
    );
    // Known difference: since Neovim 0.13, a count on "." is prepended to the
    // replayed Visual keys ("semantic" visual-repeat), so "2." re-selects a
    // different block and inserts nothing. ruvi keeps Vim's fixed-size repeat.
    assert_ruvi_only(
        "vblock_I_2dot",
        "aa\nbb\ncc\ndd\nee",
        "<C-v>jI><Esc>2j2.",
        ">aa\n>bb\n>cc\n>dd\nee",
        2,
        0,
    );
    // Same known difference as "vblock_I_2dot".
    assert_ruvi_only(
        "vblock_A_2dot",
        "aa\nbb\ncc\ndd\nee",
        "<C-v>jA!<Esc>2j2.",
        "a!a\nb!b\nc!c\nd!d\nee",
        2,
        0,
    );
    assert_oracle("2r_wide_cjk", "abcd", "2r你", "你你cd", 0, 3);
    assert_oracle(
        "tab_l_j",
        "\tab\n1234567890",
        "lj",
        "\tab\n1234567890",
        1,
        8,
    );
}

/// Brand-new reproducible bug found on post-fix follow-up probe:
/// `replace_block` loops per grapheme (`(gw / rep_w).max(1)`) instead of replacing the
/// row's contiguous `[sb..eb]` block span by total replaced display width (`span_w / rep_w`
/// copies of `ch` + `span_w % rep_w` trailing spaces), expanding 1-column chars when `ch`
/// has display width 2 (e.g. `'你'`).
#[test]
fn bug_vblock_replace_with_wide_char() {
    assert_oracle(
        "vblock_r_wide_cjk",
        "abcd\nefgh",
        "<C-v>jlr你",
        "你cd\n你gh",
        0,
        0,
    );
    assert_oracle(
        "vblock_cjk_r_wide",
        "你a好\nxy你z",
        "<C-v>jlr你",
        "你a好\n你你z",
        0,
        0,
    );
    assert_oracle(
        "vblock_3col_r_wide",
        "abcd\nefgh",
        "<C-v>j2lr你",
        "你 d\n你 h",
        0,
        0,
    );
    assert_oracle(
        "vblock_1col_r_wide",
        "abcd\nefgh",
        "<C-v>jr你",
        " bcd\n fgh",
        0,
        0,
    );
    assert_oracle(
        "vblock_tab_r_wide",
        "\tab\n1234567890",
        "<C-v>jr你",
        "你你你你ab\n你你你你90",
        0,
        0,
    );
}

/// Regression tests for the 5 Wave 2A audit fixes against headless Neovim:
/// 1. Count preservation on `g` sequences (`3gJ`, `2g;`, `2g,`).
/// 2. Visual Line `Y` and `S` without toggling out of Visual Line mode.
/// 3. Multi-line `3J` and `3gJ` final cursor column & empty-line joining.
/// 4. Visual Line paste (`Vp`) on the last line and on the full buffer.
/// 5. Register prefix honoring on `x` and `X` (`"_x`, `"ax`, `"_X`, `"aX`).
#[test]
fn wave2a_audit_fixes_parity() {
    // 1 + 3: `3gJ`, `3J`, and empty-line `3J` cursor column & join rules
    assert_oracle(
        "3gJ_count_and_col",
        "aaa\nbbb\nccc",
        "3gJ",
        "aaabbbccc",
        0,
        6,
    );
    assert_oracle(
        "3J_count_and_col",
        "aaa\nbbb\nccc",
        "3J",
        "aaa bbb ccc",
        0,
        7,
    );
    assert_oracle("3J_empty_mid_line", "aaa\n\nccc", "3J", "aaa ccc", 0, 3);

    // 1 (changelist count): `2g;` and `2g,`
    assert_oracle(
        "2gsemi_changelist",
        "one\ntwo\nthree\nfour",
        "ix<Esc>jix<Esc>jix<Esc>G2g;",
        "xone\nxtwo\nxthree\nfour",
        1,
        0,
    );
    assert_oracle(
        "2gcomma_changelist",
        "one\ntwo\nthree\nfour",
        "ix<Esc>jix<Esc>jix<Esc>0g;g;2g,",
        "xone\nxtwo\nxthree\nfour",
        2,
        0,
    );

    // 2: Visual Line `Y` and `S`
    assert_oracle("V_Y_linewise", "abc\ndef", "VYp", "abc\nabc\ndef", 1, 0);
    assert_oracle("V_S_linewise", "abc\ndef", "VSxyz<Esc>", "xyz\ndef", 0, 2);

    // 4: Visual Line `Vp` on last line and full buffer
    assert_oracle(
        "V_p_last_line",
        "one\ntwo\nthree",
        "yyGVp",
        "one\ntwo\none",
        2,
        0,
    );
    assert_oracle(
        "V_p_last_two_lines",
        "one\ntwo\nthree",
        "yyjVjp",
        "one\none",
        1,
        0,
    );
    assert_oracle("V_p_full_buffer", "only", "yyVp", "only", 0, 0);

    // 5: Register prefixes on `x` and `X`
    assert_oracle("reg_blackhole_x", "abc", "yiw\"_xp", "babcc", 0, 3);
    assert_oracle("reg_named_x", "xyz", "\"ax\"ap", "yxz", 0, 1);
    assert_oracle("reg_blackhole_big_X", "abc", "yiwl\"_Xp", "babcc", 0, 3);
    assert_oracle("reg_named_big_X", "xyz", "l\"aX\"ap", "yxz", 0, 1);
}

/// Reproducible bug (`T2.4`): zero-width end-of-line search `/$` places the cursor on `\n`,
/// which `clamp_cursor_to_normal_grapheme` clamps back to the last character of the line
/// (`byte = line_end - 1`). Pressing `n` then searches `start_byte > clamped_byte` and matches
/// the exact same line's `$` forever instead of advancing to the next line.
#[test]
fn bug_wave2b_eol_dollar_search_n_stuck_on_same_line() {
    assert_oracle(
        "eol_dollar_search_n",
        "abc\ndef\nghi",
        "/$<CR>n",
        "abc\ndef\nghi",
        1,
        2,
    );
    assert_oracle(
        "eol_dollar_search_twice",
        "abc\ndef\nghi",
        "/$<CR>/<CR>",
        "abc\ndef\nghi",
        1,
        2,
    );
}

/// Reproducible bug (`T2.4`): numeric count prefixes on `/` (`2/foo<CR>`), `?` (`2?foo<CR>`),
/// and operator-pending repeat search (`2dn`) are discarded (`*count = None` in `grammar.rs`
/// and hardcoded `count = 1` in `submit_command_mode` / `finish_search_jump`).
#[test]
fn bug_wave2b_search_count_prefix_and_operator_count() {
    assert_oracle(
        "2_slash_count",
        "foo 1 foo 2 foo 3",
        "2/foo<CR>",
        "foo 1 foo 2 foo 3",
        0,
        12,
    );
    assert_oracle(
        "2_qmark_count",
        "foo 1 foo 2 foo 3",
        "G$2?foo<CR>",
        "foo 1 foo 2 foo 3",
        0,
        6,
    );
    assert_oracle(
        "2dn_operator_count",
        "a foo b foo c",
        "/foo<CR>02dn",
        "foo c",
        0,
        0,
    );
}

/// Reproducible bug (`T2.4`): pressing `:` in Visual mode (`Vj:s/a/b/g<CR>`) does not
/// prefill `'<,'>` in the command-line, so `:s` only mutates the cursor line instead of
/// the Visual selection.
#[test]
fn bug_wave2b_visual_colon_prefills_range() {
    assert_oracle(
        "visual_line_colon_sub",
        "aaa\naaa\naaa",
        "Vj:s/a/b/g<CR>",
        "bbb\nbbb\naaa",
        1,
        0,
    );
}

/// Reproducible bug (`T2.4`): `translate_vim_replacement` translates `\$1` into `$1`
/// instead of `$$1`, causing `regex::Captures::expand` to substitute capture group 1
/// instead of literal `$1`.
#[test]
fn bug_wave2b_substitute_escaped_dollar_in_replacement() {
    let spec = ruvi_modal::parse_substitute(r":%s/(foo)/\$1/g").unwrap();
    let mut editor = EditorState::new();
    editor.open_text("foo", None);
    ruvi_modal::execute_substitute(
        &mut editor,
        &spec,
        None,
        ruvi_modal::SearchOptions::default(),
    )
    .unwrap();
    assert_eq!(editor.active_buffer().rope().to_string(), "$1");
}

#[test]
fn unicode_line_separators_stay_inside_the_line() {
    // Neovim and LSP only end a line at LF (and CR/CRLF for LSP); U+2028,
    // U+2029, U+0085, VT and FF are ordinary characters inside the line.
    for sep in ['\u{000B}', '\u{000C}', '\u{0085}', '\u{2028}', '\u{2029}'] {
        let init = format!("a{sep}b\nc");
        assert_oracle(&format!("dd_keeps_{sep:?}_in_line"), &init, "dd", "c", 0, 0);
        assert_oracle(&format!("G_skips_{sep:?}"), &init, "G", &init, 1, 0);
    }
}
