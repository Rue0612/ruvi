//! Before-and-after latency benchmark for single-character inserts on 10k and
//! 50k line buffers, both unfolded and with closed folds.

use std::hint::black_box;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use ruvi_core::coords::ByteIdx;
use ruvi_core::editor::EditorState;
use ruvi_core::tx::{ChangeSet, Edit, Transaction, TxOrigin};

const WARMUP_ITERS: usize = 10;
const MEASURE_ITERS: usize = 100;

fn build_text(lines: usize) -> String {
    let mut out = String::with_capacity(lines * 40);
    for i in 0..lines {
        use std::fmt::Write as _;
        let _ = writeln!(out, "let value_{i:05} = compute_something({i});");
    }
    out
}

fn close_sample_folds(editor: &mut EditorState, lines: usize) {
    // Close 20 non-overlapping folds spread above and below the middle edit row.
    let mid = lines / 2;
    let step = (lines / 25).max(30);
    let mut row = 10;
    while row + 20 < lines {
        if row + 20 < mid.saturating_sub(10) || row > mid + 10 {
            editor.close_fold_range(row, row + 20);
        }
        row += step;
    }
}

fn bench_scenario(label: &str, lines: usize, with_folds: bool) {
    let text = build_text(lines);
    let mut editor = EditorState::new();
    #[cfg(feature = "treesitter")]
    editor.set_grammar_registry(std::sync::Arc::new(
        ruvi_core::treesitter::GrammarRegistry::new(None),
    ));
    let id = editor.open_text(&text, Some(PathBuf::from("/bench/sample.rs")));
    editor.switch_buffer(id);
    if with_folds {
        close_sample_folds(&mut editor, lines);
    }

    let edit_row = lines / 2;
    let mut samples = Vec::with_capacity(MEASURE_ITERS);

    for iter in 0..(WARMUP_ITERS + MEASURE_ITERS) {
        let rope = editor.buffer(id).unwrap().rope().clone();
        let start = rope.line_to_byte(edit_row) + 4;
        let tx = Transaction::new(
            ChangeSet::single(Edit::new(ByteIdx(start), ByteIdx(start), "x"), &rope).unwrap(),
            None,
            None,
            None,
            TxOrigin::User,
        );

        let t0 = Instant::now();
        let edits = editor.commit_active(tx).unwrap();
        let pending = editor.sync_syntax(Duration::from_millis(4));
        let elapsed = t0.elapsed();
        black_box((edits, pending));

        if iter >= WARMUP_ITERS {
            samples.push(elapsed);
        }

        // Delete the inserted character so the line stays short across iterations.
        let rope = editor.buffer(id).unwrap().rope().clone();
        let del_tx = Transaction::new(
            ChangeSet::single(Edit::new(ByteIdx(start), ByteIdx(start + 1), ""), &rope).unwrap(),
            None,
            None,
            None,
            TxOrigin::User,
        );
        let _ = editor.commit_active(del_tx).unwrap();
        let _ = editor.sync_syntax(Duration::from_millis(4));
    }

    samples.sort_unstable();
    let p50 = samples[samples.len() / 2];
    let p99_idx = ((samples.len() * 99) / 100).min(samples.len() - 1);
    let p99 = samples[p99_idx];
    println!(
        "{label:<28} p50 = {:>8.2} us ({:.3} ms) | p99 = {:>8.2} us ({:.3} ms)",
        p50.as_secs_f64() * 1e6,
        p50.as_secs_f64() * 1e3,
        p99.as_secs_f64() * 1e6,
        p99.as_secs_f64() * 1e3,
    );
}

fn main() {
    println!("DisplayMap single-character insert benchmark ({MEASURE_ITERS} measured iters):");
    bench_scenario("10k lines (open)", 10_000, false);
    bench_scenario("10k lines (folded)", 10_000, true);
    bench_scenario("50k lines (open)", 50_000, false);
    bench_scenario("50k lines (folded)", 50_000, true);
}
