//! Going through the texts of a file (`u`, `<C-r>`, `g-`, `g+`, `:undo N`, and
//! `:earlier` and `:later` by saves), step by step beside Neovim.

use std::fs;
use std::process::{Command, Stdio};

use ruvi_core::editor::{BufferId, EditorState};
use ruvi_modal::{KeySequence, ModalEngine, ScopeContext};

use super::harness::{TempOracleDir, oracle_enabled};

const RUNS: u64 = 150;
const STEPS: usize = 30;

/// Commands that go to another text. The changes come between them.
const MOVES: [&str; 13] = [
    "u",
    "u",
    "u",
    "2u",
    "<C-r>",
    "<C-r>",
    "g-",
    "g-",
    "3g-",
    "g+",
    "2g+",
    ":earlier 1f<CR>",
    ":later 1f<CR>",
];

/// A small generator, the same on every run.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        usize::try_from(self.0 >> 33).unwrap() % sides
    }
}

fn steps(seed: u64) -> Vec<String> {
    let mut dice = Dice(seed);
    let step = |at: usize| match dice.roll(10) {
        // Each change adds its own letter, so that no two texts are the same.
        // A save comes right after a change: Neovim doesn't find the first
        // text again as a save, and Ruvi does.
        roll @ 0..4 => {
            let letter = char::from(b'A' + u8::try_from(at).unwrap());
            let save = if roll == 0 { ":w<CR>" } else { "" };
            format!("A{letter}<Esc>{save}")
        }
        4 => format!(":undo {}<CR>", dice.roll(12)),
        5 => format!(":earlier {}f<CR>", 1 + dice.roll(3)),
        _ => MOVES[dice.roll(MOVES.len())].to_owned(),
    };
    (0..STEPS).map(step).collect()
}

/// The text after each step.
fn in_ruvi(steps: &[String]) -> Vec<String> {
    let dir = TempOracleDir::new("undo_ruvi");
    let path = dir.path().join("text");
    fs::write(&path, "\n").unwrap();
    let mut editor = EditorState::new();
    editor.open_file(&path).unwrap();
    let mut modal = ModalEngine::new();
    let ctx = ScopeContext::new(BufferId(1));
    let mut texts = Vec::new();
    for step in steps {
        for &key in KeySequence::parse(step).unwrap().as_slice() {
            for action in modal.handle_key(key, &ctx) {
                // `:undo 9` without so many changes fails in both.
                let _ = modal.execute_action(action, &mut editor);
            }
        }
        texts.push(
            editor
                .active_buffer()
                .rope()
                .to_string()
                .trim_end()
                .to_owned(),
        );
    }
    texts
}

/// The same in one Neovim, a file for each of `runs`.
fn in_neovim(runs: &[Vec<String>]) -> Vec<Vec<String>> {
    let dir = TempOracleDir::new("undo_nvim");
    let (keys, out) = (dir.path().join("keys"), dir.path().join("out"));
    let lines: Vec<String> = runs.iter().map(|steps| steps.join("\t")).collect();
    fs::write(&keys, lines.join("\n")).unwrap();
    let script = dir.path().join("run.lua");
    let lua = r#"
vim.o.swapfile = false
-- Neither the disk nor a message (hence `silent!`) should make it wait.
vim.o.fsync = false
local out = {}
for number, line in ipairs(vim.fn.readfile("keys")) do
  vim.fn.writefile({ "" }, "text" .. number)
  vim.cmd("silent edit! text" .. number)
  local texts = {}
  for _, step in ipairs(vim.split(line, "\t")) do
    local keys = vim.api.nvim_replace_termcodes((step:gsub(":", ":silent! ")), true, true, true)
    pcall(vim.api.nvim_feedkeys, keys, "tx", false)
    table.insert(texts, vim.fn.getline(1))
  end
  table.insert(out, table.concat(texts, "\t"))
end
vim.fn.writefile(out, "out")
"#;
    fs::write(&script, lua).unwrap();
    let ended = Command::new("nvim")
        .args(["--headless", "--clean", "-u", "NONE", "-i", "NONE", "-n"])
        .args(["-c", "luafile run.lua", "-c", "qa!"])
        .current_dir(dir.path())
        .stdin(Stdio::null())
        .env("NVIM_LOG_FILE", dir.path().join("log"))
        .env("XDG_STATE_HOME", dir.path())
        .output()
        .expect("spawn nvim");
    let told = String::from_utf8_lossy(&ended.stderr).into_owned();
    let read = fs::read_to_string(&out).unwrap_or_else(|_| panic!("{told}"));
    let texts = |line: &str| line.split('\t').map(str::to_owned).collect();
    read.lines().map(texts).collect()
}

#[test]
fn oracle_every_text_comes_back_as_in_neovim() {
    if !oracle_enabled() {
        return;
    }
    let runs: Vec<_> = (1..=RUNS).map(steps).collect();
    let theirs = in_neovim(&runs);
    assert_eq!(theirs.len(), runs.len());
    for (steps, theirs) in runs.iter().zip(&theirs) {
        let ours = in_ruvi(steps);
        let same = ours.iter().zip(theirs).take_while(|(a, b)| a == b).count();
        assert!(
            same == steps.len(),
            "after {:?}\n  ruvi {:?}\n  nvim {:?}",
            &steps[..=same],
            ours[same],
            theirs[same]
        );
    }
}
