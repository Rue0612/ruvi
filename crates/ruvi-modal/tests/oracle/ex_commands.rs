//! The `:` commands that edit text, compared with Neovim. The cases are in
//! `ex_cases/`, one on each line.

use super::harness::{EditorOutcomeSnapshot, assert_folds_match_oracle};
use super::harness::{oracle_enabled, run_nvim, run_ruvi};

/// How many Neovims run at once.
const AT_ONCE: usize = 8;

/// What `{files}` stands for in a case: the files that `:r` reads.
const FILES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/oracle/ex_cases/files");

struct Case {
    text: String,
    keys: String,
    want: EditorOutcomeSnapshot,
    /// What the error of the last command holds; empty for none.
    error: &'static str,
}

fn unescape(text: &str) -> String {
    text.replace("\\n", "\n").replace("\\t", "\t")
}

fn parse_case(line: &'static str, text: &str) -> Case {
    let (keys, want) = line.split_once(" => ").expect("keys => text");
    let (after, place) = want.rsplit_once(" @").expect("text @row,column");
    let (place, error) = place.split_once(' ').unwrap_or((place, ""));
    let (row, column) = place.split_once(',').expect("row,column");
    Case {
        text: text.to_owned(),
        keys: keys.replace("{files}", FILES),
        want: EditorOutcomeSnapshot {
            text: unescape(after),
            row: row.parse().expect("row"),
            byte_col: column.parse().expect("column"),
            mode: "NORMAL",
        },
        error,
    }
}

fn parse_cases(file: &'static str) -> Vec<Case> {
    let mut text = String::new();
    let mut cases = Vec::new();
    for line in file.lines() {
        if let Some(start) = line.strip_prefix("text ") {
            text = unescape(start);
        } else if !line.is_empty() && !line.starts_with('#') {
            cases.push(parse_case(line, &text));
        }
    }
    cases
}

/// What went wrong with `case`, if anything.
fn failure(case: &Case) -> Option<String> {
    let Case {
        text,
        keys,
        want,
        error,
    } = case;
    let (got, outcome, _) = run_ruvi(text, keys);
    let told = outcome.err().map(|e| e.to_string()).unwrap_or_default();
    if !error.is_empty() && !told.contains(error) {
        return Some(format!("{text:?} {keys}\n  want {error}\n  told {told:?}"));
    }
    // Both, since only CI has the Neovim.
    let mut wrong = String::new();
    if got != *want {
        wrong = format!("\n  ruvi {got:?}");
    }
    if oracle_enabled() {
        let nvim = run_nvim(text, keys);
        if nvim != *want {
            wrong = format!("{wrong}\n  nvim {nvim:?}");
        }
    }
    (!wrong.is_empty()).then(|| format!("{text:?} {keys}\n  want {want:?}{wrong}"))
}

fn check(file: &'static str) {
    let cases = parse_cases(file);
    let mut failures = Vec::new();
    for group in cases.chunks(AT_ONCE) {
        std::thread::scope(|scope| {
            let running: Vec<_> = group
                .iter()
                .map(|case| scope.spawn(|| failure(case)))
                .collect();
            for case in running {
                failures.extend(case.join().expect("case doesn't panic"));
            }
        });
    }
    assert!(
        failures.is_empty(),
        "{} of {} failed\n{}",
        failures.len(),
        cases.len(),
        failures.join("\n")
    );
}

#[test]
fn oracle_ranges_and_line_commands() {
    check(include_str!("ex_cases/lines.txt"));
}

#[test]
fn oracle_repeated_substitute_and_bars() {
    check(include_str!("ex_cases/repeat_and_bars.txt"));
}

#[test]
fn oracle_normal() {
    check(include_str!("ex_cases/normal.txt"));
}

#[test]
fn oracle_sort() {
    check(include_str!("ex_cases/sort.txt"));
}

#[test]
fn oracle_retab() {
    check(include_str!("ex_cases/retab.txt"));
}

#[test]
fn oracle_rare_selections() {
    check(include_str!("ex_cases/rare_selections.txt"));
}

#[test]
fn oracle_global() {
    check(include_str!("ex_cases/global.txt"));
}

#[test]
fn oracle_programs() {
    check(include_str!("ex_cases/programs.txt"));
}

#[test]
fn oracle_operator_that_asks_for_a_program() {
    check(include_str!("ex_cases/filter_key.txt"));
}

#[test]
fn oracle_read_files() {
    check(include_str!("ex_cases/read_files.txt"));
}

#[test]
fn oracle_macros() {
    check(include_str!("ex_cases/macros.txt"));
}

#[test]
fn oracle_undo_and_redo_cursor() {
    check(include_str!("ex_cases/redo.txt"));
}

#[test]
fn earlier_and_later() {
    check(include_str!("ex_cases/earlier.txt"));
}

#[test]
fn oracle_literal_keys() {
    check(include_str!("ex_cases/literal_keys.txt"));
}

#[test]
fn oracle_closed_folds() {
    let text = "one\n  two\nthree\n\tfour\nfive";
    let folds = &[(1, 2)];
    for (keys, want, row, column) in [
        (":2d<CR>", "one\n\tfour\nfive", 1, 1),
        (
            ":2y<CR>GP",
            "one\n  two\nthree\n\tfour\n  two\nthree\nfive",
            4,
            2,
        ),
        (
            ":3t$<CR>",
            "one\n  two\nthree\n\tfour\nfive\n  two\nthree",
            6,
            0,
        ),
        (":2m$<CR>", "one\n\tfour\nfive\n  two\nthree", 4, 0),
        (":2norm Ax<CR>", "one\n  twox\nthree\n\tfour\nfive", 1, 5),
        (
            ":1,2norm Ax<CR>",
            "onex\n  twox\nthreex\n\tfour\nfive",
            2,
            5,
        ),
        (":g/two/d<CR>", "one\nthree\n\tfour\nfive", 1, 0),
        (
            "j!!sed s/$/x/<CR>",
            "one\n  twox\nthreex\n\tfour\nfive",
            1,
            2,
        ),
        (
            "!jsed s/$/x/<CR>",
            "onex\n  twox\nthreex\n\tfour\nfive",
            0,
            0,
        ),
        (":1m2<CR>", "  two\none\nthree\n\tfour\nfive", 1, 0),
    ] {
        assert_folds_match_oracle(keys, text, folds, keys, want, row, column, "NORMAL");
    }
}
