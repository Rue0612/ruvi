//! Before-and-after latency benchmark for diff mode `render_snapshot` and
//! burst buffer edits on a 10,000-line diff pair with 2,000 modified lines.

use std::fmt::Write as _;
use std::hint::black_box;
use std::time::Instant;

use ruvi_core::coords::ByteIdx;
use ruvi_core::editor::EditorState;
use ruvi_core::layout::SplitAxis;
use ruvi_core::tx::{ChangeSet, Edit, Transaction, TxOrigin};

const TOTAL_LINES: usize = 10_000;
const MODIFIED_EVERY: usize = 5; // 2,000 modified lines out of 10,000
const SNAPSHOT_ITERS: u32 = 100;
const BURST_EDITS: usize = 20;
const BURST_ROUNDS: usize = 5;

fn build_diff_texts() -> (String, String) {
    let mut left = String::with_capacity(TOTAL_LINES * 48);
    let mut right = String::with_capacity(TOTAL_LINES * 48);
    for i in 0..TOTAL_LINES {
        let _ = writeln!(left, "let value_{i:05} = compute_alpha({i});");
        if i % MODIFIED_EVERY == 0 {
            let _ = writeln!(right, "let value_{i:05} = compute_omega({i});");
        } else {
            let _ = writeln!(right, "let value_{i:05} = compute_alpha({i});");
        }
    }
    (left, right)
}

fn setup_diff_editor() -> EditorState {
    let (left_text, right_text) = build_diff_texts();
    let mut editor = EditorState::new();
    editor.open_text(&left_text, None);
    let left_win = editor.active_window_id();
    let right_win = editor.split_active(SplitAxis::Vertical, true);
    editor.open_text(&right_text, None);
    editor.enable_diff_pair(left_win, right_win);
    editor.sync_visible_viewports(160, 48, |_, _| 6);
    editor
}

fn bench_render_snapshots(editor: &EditorState) {
    // Warmup
    for _ in 0..5 {
        black_box(editor.render_snapshot("NORMAL", None, None));
    }

    let t0 = Instant::now();
    for _ in 0..SNAPSHOT_ITERS {
        black_box(editor.render_snapshot("NORMAL", None, None));
    }
    let total = t0.elapsed();
    let per_frame_us = total.as_secs_f64() * 1e6 / f64::from(SNAPSHOT_ITERS);
    println!(
        "render_snapshot x{SNAPSHOT_ITERS}: total = {:.3} ms | avg = {:.2} us/frame",
        total.as_secs_f64() * 1e3,
        per_frame_us,
    );
}

fn bench_burst_edits(editor: &mut EditorState) {
    let mut samples = Vec::with_capacity(BURST_ROUNDS);
    for round in 0..BURST_ROUNDS {
        let t0 = Instant::now();
        for step in 0..BURST_EDITS {
            let rope = editor.active_buffer().rope().clone();
            let row = (round * BURST_EDITS + step) % 30;
            let pos = rope.line_to_byte(row) + 4;
            let tx = Transaction::new(
                ChangeSet::single(Edit::new(ByteIdx(pos), ByteIdx(pos), "x"), &rope).unwrap(),
                None,
                None,
                None,
                TxOrigin::User,
            );
            black_box(editor.commit_active(tx).unwrap());
        }
        editor.sync_visible_viewports(160, 48, |_, _| 6);
        black_box(editor.render_snapshot("NORMAL", None, None));
        samples.push(t0.elapsed());
    }
    samples.sort_unstable();
    let median = samples[samples.len() / 2];
    println!(
        "burst_edits ({BURST_EDITS} commits + 1 sync + 1 snapshot, median of {BURST_ROUNDS}): {:.3} ms",
        median.as_secs_f64() * 1e3,
    );
}

fn main() {
    println!(
        "Diff snapshot & burst-edit benchmark ({TOTAL_LINES} lines, {} modified):",
        TOTAL_LINES / MODIFIED_EVERY,
    );
    let mut editor = setup_diff_editor();
    bench_render_snapshots(&editor);
    bench_burst_edits(&mut editor);
}
