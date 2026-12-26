//! Before-and-after latency benchmark for `EditorState::render_snapshot`
//! on a 5,000-diagnostic buffer across 4 split windows.

use std::fmt::Write as _;
use std::hint::black_box;
use std::time::{Duration, Instant};

use ruvi_core::coords::CharIdx;
use ruvi_core::diagnostics::{self, Diagnostic, DiagnosticSeverity, DiagnosticStore};
use ruvi_core::editor::{BufferId, EditorState};
use ruvi_core::layout::SplitAxis;

const LINES: usize = 5_000;
const WARMUP_ITERS: usize = 10;
const MEASURE_ITERS: usize = 100;

fn build_text(lines: usize) -> String {
    let mut out = String::with_capacity(lines * 36);
    for i in 0..lines {
        let _ = writeln!(out, "let value_{i:05} = compute_value({i});");
    }
    out
}

fn build_diagnostics(rope: &ropey::Rope) -> Vec<Diagnostic> {
    let sevs = [
        DiagnosticSeverity::Error,
        DiagnosticSeverity::Warn,
        DiagnosticSeverity::Info,
        DiagnosticSeverity::Hint,
    ];
    let mut out = Vec::with_capacity(LINES);
    for i in 0..LINES {
        let start = rope.line_to_byte(i);
        let end = if i % 100 == 0 && i + 3 < LINES {
            rope.line_to_byte(i + 3) + 4
        } else {
            start + 3
        };
        out.push(Diagnostic {
            range: start..end,
            severity: sevs[i % 4],
            message: format!("diagnostic message on line {i}"),
            source: Some("rustc".to_owned()),
            code: Some("E0308".to_owned()),
            server: "rust-analyzer".to_owned(),
        });
    }
    out
}

fn report(label: &str, samples: &mut [Duration]) {
    samples.sort_unstable();
    let p50 = samples[samples.len() / 2];
    let p99_idx = ((samples.len() * 99) / 100).min(samples.len() - 1);
    let p99 = samples[p99_idx];
    println!(
        "{label:<42} p50 = {:>8.2} us ({:.3} ms) | p99 = {:>8.2} us ({:.3} ms)",
        p50.as_secs_f64() * 1e6,
        p50.as_secs_f64() * 1e3,
        p99.as_secs_f64() * 1e6,
        p99.as_secs_f64() * 1e3,
    );
}

fn main() {
    let text = build_text(LINES);
    let mut editor = EditorState::new();
    let buf_id = editor.open_text(&text, None);
    editor.switch_buffer(buf_id);

    let (base, diags) = {
        let buf = editor.buffer(buf_id).unwrap();
        (buf.version(), build_diagnostics(buf.rope()))
    };

    let mut store = DiagnosticStore::default();
    store.publish(
        BufferId(1),
        "rust-analyzer",
        base,
        diags.clone(),
        editor.buffer(buf_id).unwrap(),
    );
    assert!(editor.publish_diagnostics(buf_id, "rust-analyzer", base, diags));

    let w1 = editor.active_window_id();
    let w2 = editor.split_active(SplitAxis::Vertical, true);
    let w3 = editor.split_active(SplitAxis::Horizontal, true);
    editor.focus_window(w1);
    let w4 = editor.split_active(SplitAxis::Horizontal, true);

    let rope = editor.buffer(buf_id).unwrap().rope().clone();
    for (wid, row) in [(w1, 10), (w2, 1_200), (w3, 2_500), (w4, 4_200)] {
        editor.focus_window(wid);
        editor.set_cursor(CharIdx(rope.line_to_char(row)));
    }
    editor.sync_visible_viewports(160, 48, |_, _| 6);

    let windows: Vec<std::ops::Range<usize>> = editor
        .render_snapshot("NORMAL", None, None)
        .windows
        .iter()
        .map(|w| {
            let top = w.top_visual_row.0;
            top..(top + usize::from(w.rect.height) + 2)
        })
        .collect();
    let buf = editor.buffer(buf_id).unwrap();

    // Baseline: old per-window pattern (2x `for_buffer` + full `rows` + `counts`).
    let mut baseline_samples = Vec::with_capacity(MEASURE_ITERS);
    for iter in 0..(WARMUP_ITERS + MEASURE_ITERS) {
        let t0 = Instant::now();
        for vp in &windows {
            let all_for_rows = store.for_buffer(BufferId(1), buf);
            let r = diagnostics::rows(&all_for_rows, buf, vp.clone());
            let all_for_counts = store.for_buffer(BufferId(1), buf);
            let c = diagnostics::counts(&all_for_counts);
            black_box((r, c));
        }
        let elapsed = t0.elapsed();
        if iter >= WARMUP_ITERS {
            baseline_samples.push(elapsed);
        }
    }

    // Optimized: new per-window `rows_for_buffer` + `counts_for_buffer`.
    let mut optimized_samples = Vec::with_capacity(MEASURE_ITERS);
    for iter in 0..(WARMUP_ITERS + MEASURE_ITERS) {
        let t0 = Instant::now();
        for vp in &windows {
            let r = store.rows_for_buffer(BufferId(1), buf, vp.clone());
            let c = store.counts_for_buffer(BufferId(1), buf);
            black_box((r, c));
        }
        let elapsed = t0.elapsed();
        if iter >= WARMUP_ITERS {
            optimized_samples.push(elapsed);
        }
    }

    // Full `EditorState::render_snapshot` across 4 split windows.
    let mut snapshot_samples = Vec::with_capacity(MEASURE_ITERS);
    for iter in 0..(WARMUP_ITERS + MEASURE_ITERS) {
        let t0 = Instant::now();
        let snap = editor.render_snapshot("NORMAL", None, None);
        let elapsed = t0.elapsed();
        black_box(snap);
        if iter >= WARMUP_ITERS {
            snapshot_samples.push(elapsed);
        }
    }

    println!(
        "Diagnostics snapshot benchmark ({LINES} diagnostics, 4 split windows, {MEASURE_ITERS} iters):"
    );
    report(
        "Baseline (4x 2*for_buffer + rows + counts)",
        &mut baseline_samples,
    );
    report(
        "Optimized (4x rows_for_buffer + counts)",
        &mut optimized_samples,
    );
    report("Full EditorState::render_snapshot", &mut snapshot_samples);
}
