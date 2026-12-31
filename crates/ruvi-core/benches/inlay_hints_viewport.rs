//! Before-and-after benchmark comparing whole-file all-buffer inlay hint
//! syncing against visible-viewport-scoped inlay hint syncing in a
//! multi-buffer workspace (20 buffers x 2,000 lines, 2 visible splits).

use std::fmt::Write as _;
use std::hint::black_box;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use ruvi_core::coords::{ByteIdx, VisualRow};
use ruvi_core::display_map::InlaySpan;
use ruvi_core::editor::{BufferId, EditorState};
use ruvi_core::layout::SplitAxis;

const BUFFERS: usize = 20;
const LINES_PER_BUFFER: usize = 2_000;
const VIEWPORT_ROWS: u16 = 40;
const OVERSCAN_LINES: usize = 50;
const WARMUP_ITERS: usize = 5;
const MEASURE_ITERS: usize = 40;

fn build_text(lines: usize) -> String {
    let mut out = String::with_capacity(lines * 28);
    for i in 0..lines {
        let _ = writeln!(out, "let v_{i:04} = compute({i});");
    }
    out
}

fn build_hints_in_lines(rope: &ropey::Rope, start: usize, end: usize) -> Vec<InlaySpan> {
    let mut out = Vec::with_capacity(end.saturating_sub(start));
    for line in start..end.min(rope.len_lines()) {
        let byte = rope.line_to_byte(line) + 10;
        if byte <= rope.len_bytes() {
            out.push(InlaySpan {
                pos: ByteIdx(byte),
                text: ": i32".into(),
            });
        }
    }
    out
}

fn report(label: &str, samples: &mut [Duration]) {
    samples.sort_unstable();
    let p50 = samples[samples.len() / 2];
    let p99_idx = ((samples.len() * 99) / 100).min(samples.len() - 1);
    let p99 = samples[p99_idx];
    println!(
        "{label:<46} p50 = {:>8.2} us ({:.3} ms) | p99 = {:>8.2} us ({:.3} ms)",
        p50.as_secs_f64() * 1e6,
        p50.as_secs_f64() * 1e3,
        p99.as_secs_f64() * 1e6,
        p99.as_secs_f64() * 1e3,
    );
}

fn setup_editor() -> (EditorState, Vec<BufferId>) {
    let text = build_text(LINES_PER_BUFFER);
    let mut ed = EditorState::new();
    let mut ids = Vec::with_capacity(BUFFERS);
    for i in 0..BUFFERS {
        ids.push(ed.open_text(&text, Some(PathBuf::from(format!("/work/f{i:02}.rs")))));
    }
    ed.set_viewport(80, VIEWPORT_ROWS);
    ed.switch_buffer(ids[0]);
    let _split = ed.split_active(SplitAxis::Vertical, true);
    ed.switch_buffer(ids[1]);
    ed.set_viewport(80, VIEWPORT_ROWS);
    ed.set_active_top_visual_row(VisualRow(400));
    (ed, ids)
}

fn main() {
    let (mut ed, ids) = setup_editor();

    // 1. Compare request volume and requested line span per sync cycle.
    let legacy_requests = ed.buffer_ids().count();
    let legacy_lines: usize = ed
        .buffer_ids()
        .filter_map(|id| ed.buffer(id))
        .map(|b| b.rope().len_lines())
        .sum();

    let visible = ed.visible_buffer_ranges();
    let scoped_requests = visible.len();
    let scoped_lines: usize = visible
        .iter()
        .map(|(id, r)| {
            let max_lines = ed.buffer(*id).unwrap().rope().len_lines();
            let start = r.start.saturating_sub(OVERSCAN_LINES);
            let end = r.end.saturating_add(OVERSCAN_LINES).min(max_lines);
            end.saturating_sub(start)
        })
        .sum();

    println!(
        "=== Multi-buffer inlay hint request volume ({BUFFERS} buffers x {LINES_PER_BUFFER} lines, 2 splits) ==="
    );
    println!(
        "Legacy (all buffers, whole file):  {legacy_requests:>2} requests, {legacy_lines:>6} lines/cycle"
    );
    println!(
        "Scoped (visible splits + overscan): {scoped_requests:>2} requests, {scoped_lines:>6} lines/cycle"
    );
    let ratio = |a: usize, b: usize| {
        f64::from(u32::try_from(a).unwrap_or(u32::MAX))
            / f64::from(u32::try_from(b.max(1)).unwrap_or(u32::MAX))
    };
    println!(
        "Reduction: {:.1}x fewer requests, {:.1}x fewer requested lines\n",
        ratio(legacy_requests, scoped_requests),
        ratio(legacy_lines, scoped_lines),
    );

    // 2. Compare latency of applying whole-file hints vs viewport-scoped hints.
    let (v0, whole_spans, scoped_range, scoped_spans) = {
        let buf = ed.buffer(ids[1]).unwrap();
        let rope = buf.rope();
        let whole = build_hints_in_lines(rope, 0, LINES_PER_BUFFER);
        let start = 400usize.saturating_sub(OVERSCAN_LINES);
        let end = (400 + usize::from(VIEWPORT_ROWS) + OVERSCAN_LINES).min(LINES_PER_BUFFER);
        let byte_range = rope.line_to_byte(start)..rope.line_to_byte(end);
        let scoped = build_hints_in_lines(rope, start, end);
        (buf.version(), whole, byte_range, scoped)
    };

    let mut whole_samples = Vec::with_capacity(MEASURE_ITERS);
    for i in 0..(WARMUP_ITERS + MEASURE_ITERS) {
        ed.set_inlay_hints(ids[1], v0, Vec::new());
        let start = Instant::now();
        let changed = ed.set_inlay_hints(ids[1], v0, whole_spans.clone());
        let elapsed = start.elapsed();
        black_box(changed);
        if i >= WARMUP_ITERS {
            whole_samples.push(elapsed);
        }
    }

    let mut scoped_samples = Vec::with_capacity(MEASURE_ITERS);
    for i in 0..(WARMUP_ITERS + MEASURE_ITERS) {
        ed.set_inlay_hints(ids[1], v0, Vec::new());
        let start = Instant::now();
        let changed = ed.merge_inlay_hints(ids[1], v0, scoped_range.clone(), scoped_spans.clone());
        let elapsed = start.elapsed();
        black_box(changed);
        if i >= WARMUP_ITERS {
            scoped_samples.push(elapsed);
        }
    }

    // 3. Repeated identical reply skips display map rebuild completely.
    let gen_before = ed.buffer(ids[1]).unwrap().inlays().generation();
    let mut noop_samples = Vec::with_capacity(MEASURE_ITERS);
    for i in 0..(WARMUP_ITERS + MEASURE_ITERS) {
        let start = Instant::now();
        let changed = ed.merge_inlay_hints(ids[1], v0, scoped_range.clone(), scoped_spans.clone());
        let elapsed = start.elapsed();
        assert!(!changed);
        if i >= WARMUP_ITERS {
            noop_samples.push(elapsed);
        }
    }
    let gen_after = ed.buffer(ids[1]).unwrap().inlays().generation();
    assert_eq!(
        gen_before, gen_after,
        "identical merge must skip display map rebuilds"
    );

    report(
        "Legacy set_inlay_hints (whole file, 2k lines)",
        &mut whole_samples,
    );
    report(
        "Scoped merge_inlay_hints (viewport+overscan)",
        &mut scoped_samples,
    );
    report(
        "Identical merge_inlay_hints (0 rebuilds)",
        &mut noop_samples,
    );
}
