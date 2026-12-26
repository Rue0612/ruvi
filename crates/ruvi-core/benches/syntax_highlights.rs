//! Micro-benchmark comparing before-and-after highlight runtime on:
//! 1. A 500 KiB minified JSON line (per-byte overlap paint vs sweep-line).
//! 2. A viewport with a 5,000-line closed fold (contiguous range vs fold-skipping).

use std::hint::black_box;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ropey::Rope;
use ruvi_core::editor::EditorState;
use ruvi_core::treesitter::{
    GrammarRegistry, HighlightSpan, Syntax, install_package, read_manifest,
};

const WARMUP_ITERS: usize = 5;
const MEASURE_ITERS: usize = 30;
const BUDGET: Duration = Duration::from_secs(5);

fn json_registry() -> (tempfile::TempDir, Arc<GrammarRegistry>) {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/grammars/json");
    let tmp = tempfile::tempdir().unwrap();
    let manifest = read_manifest(&fixture).unwrap();
    install_package(tmp.path(), &fixture, None, &manifest).unwrap();
    let registry = Arc::new(GrammarRegistry::new(Some(tmp.path().to_path_buf())));
    (tmp, registry)
}

/// Baseline per-byte overlap painter (the implementation replaced by sweep-line).
fn baseline_per_byte_paint(
    range: Range<usize>,
    mut found: Vec<(usize, usize, usize, u32)>,
) -> Vec<HighlightSpan> {
    found.sort_by(|a, b| (b.1 - b.0).cmp(&(a.1 - a.0)).then(b.2.cmp(&a.2)));
    let mut paint: Vec<Option<u32>> = vec![None; range.len()];
    for (start, end, _, capture) in found {
        paint[start - range.start..end - range.start].fill(Some(capture));
    }
    let mut spans: Vec<HighlightSpan> = Vec::new();
    for (offset, capture) in paint.into_iter().enumerate() {
        let Some(capture) = capture else { continue };
        let byte = range.start + offset;
        match spans.last_mut() {
            Some(last) if last.end_byte == byte && last.capture == capture => last.end_byte += 1,
            _ => spans.push(HighlightSpan {
                start_byte: byte,
                end_byte: byte + 1,
                capture,
            }),
        }
    }
    spans
}

fn measure(mut f: impl FnMut()) -> (Duration, Duration) {
    let mut samples = Vec::with_capacity(MEASURE_ITERS);
    for iter in 0..(WARMUP_ITERS + MEASURE_ITERS) {
        let t0 = Instant::now();
        f();
        let elapsed = t0.elapsed();
        if iter >= WARMUP_ITERS {
            samples.push(elapsed);
        }
    }
    samples.sort_unstable();
    let p50 = samples[samples.len() / 2];
    let p99_idx = ((samples.len() * 99) / 100).min(samples.len() - 1);
    (p50, samples[p99_idx])
}

fn print_comparison(label: &str, before: (Duration, Duration), after: (Duration, Duration)) {
    let speedup = before.0.as_secs_f64() / after.0.as_secs_f64().max(1e-9);
    println!(
        "{label}:\n  before: p50 = {:>8.2} us | p99 = {:>8.2} us\n  after:  p50 = {:>8.2} us | p99 = {:>8.2} us\n  speedup: {speedup:.1}x",
        before.0.as_secs_f64() * 1e6,
        before.1.as_secs_f64() * 1e6,
        after.0.as_secs_f64() * 1e6,
        after.1.as_secs_f64() * 1e6,
    );
}

fn bench_minified_500k_line(registry: &Arc<GrammarRegistry>) {
    let payload = "a".repeat(500 * 1024);
    let text = format!("{{\"k\":\"{payload}\",\"n\":42,\"ok\":true}}\n");
    let rope = Rope::from_str(&text);
    let config = registry.load("json").unwrap();
    let mut syntax = Syntax::new(config).unwrap();
    syntax.parse(&rope, BUDGET).unwrap();
    let full = 0..rope.len_bytes();

    // Capture list equivalent to the sparse captures on this 500 KiB line.
    let after_spans = syntax.highlights(&rope, full.clone(), BUDGET);
    let synthetic_captures: Vec<(usize, usize, usize, u32)> = after_spans
        .iter()
        .enumerate()
        .map(|(i, s)| (s.start_byte, s.end_byte, i % 4, s.capture))
        .collect();

    let before = measure(|| {
        black_box(baseline_per_byte_paint(
            full.clone(),
            synthetic_captures.clone(),
        ));
    });
    let after = measure(|| {
        black_box(syntax.highlights(&rope, full.clone(), BUDGET));
    });
    print_comparison(
        "500 KiB minified line (per-byte paint vs full sweep-line highlights)",
        before,
        after,
    );
}

fn bench_closed_fold_5000_lines(registry: &Arc<GrammarRegistry>) {
    let mut text = String::from("{\n  \"head\": [\n");
    for i in 0..5_000 {
        use std::fmt::Write as _;
        let comma = if i + 1 < 5_000 { "," } else { "" };
        let _ = writeln!(text, "    {{\"item_{i}\": {i}}}{comma}");
    }
    text.push_str("  ],\n  \"tail\": 99\n}\n");

    let mut editor = EditorState::new();
    editor.set_grammar_registry(Arc::clone(registry));
    let id = editor.open_text(&text, Some(PathBuf::from("/bench/folded.json")));
    editor.switch_buffer(id);
    editor.sync_visible_viewports(80, 24, |_, _| 0);
    while editor.sync_syntax(BUDGET) {}

    // Before: querying the full contiguous byte range across the 5,000-line fold.
    let rope = editor.buffer(id).unwrap().rope().clone();
    let config = registry.load("json").unwrap();
    let mut syntax = Syntax::new(config).unwrap();
    syntax.parse(&rope, BUDGET).unwrap();
    let contiguous_bytes = rope.line_to_byte(0)..rope.line_to_byte(5_005);

    let before = measure(|| {
        black_box(syntax.highlights(&rope, contiguous_bytes.clone(), Duration::from_millis(4)));
    });

    // After: fold closed, render_snapshot skips hidden fold rows via visible_highlight_row_ranges.
    editor.close_fold_range(1, 5_002);
    let after = measure(|| {
        let snap = editor.render_snapshot("NORMAL", None, None);
        black_box(snap.windows[0].syntax_highlights.len());
    });
    print_comparison(
        "5,000-line closed fold viewport (contiguous query vs fold-skipping snapshot)",
        before,
        after,
    );
}

fn main() {
    let (_tmp, registry) = json_registry();
    println!("Syntax highlight benchmark ({MEASURE_ITERS} measured iters):");
    bench_minified_500k_line(&registry);
    bench_closed_fold_5000_lines(&registry);
}
