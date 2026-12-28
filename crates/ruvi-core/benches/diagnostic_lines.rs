//! Latency benchmark for `EditorState::sync_diagnostic_lines` and
//! `EditorState::render_snapshot` on a 2,000-line buffer with 500 plugin
//! diagnostics, 500 LSP diagnostics, and 4 tabs.

use std::fmt::Write as _;
use std::hint::black_box;
use std::time::{Duration, Instant};

use ruvi_core::coords::{ByteIdx, CharIdx};
use ruvi_core::diagnostics::{Diagnostic, DiagnosticSeverity};
use ruvi_core::editor::{BufferId, EditorState};
use ruvi_core::tx::{ChangeSet, Edit, Transaction, TxOrigin};

const LINES: usize = 2_000;
const PLUGIN_DIAGS: usize = 500;
const LSP_DIAGS: usize = 500;
const TABS: usize = 4;
const STEADY_FRAMES: u32 = 1_000;
const EDIT_FRAMES: u32 = 100;

fn build_text(lines: usize) -> String {
    let mut out = String::with_capacity(lines * 40);
    for i in 0..lines {
        let _ = writeln!(out, "    let value_{i:04} = compute_value({i});");
    }
    out
}

fn build_diagnostics(
    rope: &ropey::Rope,
    count: usize,
    stride: usize,
    offset: usize,
    server: &str,
) -> Vec<Diagnostic> {
    let sevs = [
        DiagnosticSeverity::Error,
        DiagnosticSeverity::Warn,
        DiagnosticSeverity::Info,
        DiagnosticSeverity::Hint,
    ];
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let line = (i * stride + offset) % LINES;
        let start = rope.line_to_byte(line) + 4;
        let end = start + 5;
        let message = format!(
            "diagnostic #{i} on line {line}: this is a detailed message that wraps across multiple columns in a typical split window"
        );
        out.push(Diagnostic {
            range: start..end,
            severity: sevs[i % 4],
            message,
            source: Some("bench".to_owned()),
            code: Some(format!("D{i:04}")),
            server: server.to_owned(),
        });
    }
    out
}

fn setup_editor() -> (EditorState, BufferId) {
    let text = build_text(LINES);
    let mut editor = EditorState::new();
    let mut first_buf = None;

    for tab_idx in 0..TABS {
        if tab_idx > 0 {
            editor.new_tab();
        }
        let buf_id = editor.open_text(&text, None);
        editor.switch_buffer(buf_id);
        let (base, plugin_diags, lsp_diags) = {
            let buf = editor.buffer(buf_id).unwrap();
            (
                buf.version(),
                build_diagnostics(buf.rope(), PLUGIN_DIAGS, 4, 0, "plugin:bench"),
                build_diagnostics(buf.rope(), LSP_DIAGS, 4, 2, "rust-analyzer"),
            )
        };
        assert!(editor.publish_diagnostics(buf_id, "plugin:bench", base, plugin_diags));
        assert!(editor.publish_diagnostics(buf_id, "rust-analyzer", base, lsp_diags));
        editor.sync_visible_viewports(120, 40, |_, _| 6);
        if first_buf.is_none() {
            first_buf = Some(buf_id);
        }
    }

    let first_tab = editor.tab_order()[0];
    editor.switch_tab(first_tab);
    editor.sync_visible_viewports(120, 40, |_, _| 6);
    // Warm up once so initial sync is populated.
    editor.sync_diagnostic_lines();
    (editor, first_buf.unwrap())
}

fn report(label: &str, total: Duration, frames: u32) {
    let total_ms = total.as_secs_f64() * 1e3;
    let per_frame_us = total.as_secs_f64() * 1e6 / f64::from(frames);
    println!("{label:<46} total = {total_ms:>8.2} ms | per-frame = {per_frame_us:>8.2} us");
}

fn main() {
    let (mut editor, buf_id) = setup_editor();

    // 1. 1,000 steady-state frames (cursor movement, sync_diagnostic_lines + render_snapshot).
    let t0 = Instant::now();
    for frame in 0..STEADY_FRAMES {
        let row = (frame as usize) % 30;
        let ch = editor.buffer(buf_id).unwrap().rope().line_to_char(row);
        editor.set_cursor(CharIdx(ch));
        editor.sync_diagnostic_lines();
        let snap = editor.render_snapshot("NORMAL", None, None);
        black_box(snap);
    }
    let steady_total = t0.elapsed();

    // 2. 1,000 steady-state sync_diagnostic_lines-only calls.
    let t1 = Instant::now();
    for _ in 0..STEADY_FRAMES {
        editor.sync_diagnostic_lines();
    }
    let sync_only_total = t1.elapsed();

    // 3. 100 edit frames (buffer edit + sync_diagnostic_lines + render_snapshot).
    let t2 = Instant::now();
    for frame in 0..EDIT_FRAMES {
        let buf = editor.buffer_mut(buf_id).unwrap();
        let insert = if frame % 2 == 0 { " " } else { "" };
        let end = usize::from(frame % 2 != 0);
        let changes =
            ChangeSet::single(Edit::new(ByteIdx(0), ByteIdx(end), insert), buf.rope()).unwrap();
        buf.commit(Transaction::new(changes, None, None, None, TxOrigin::User))
            .unwrap();
        editor.sync_visible_viewports(120, 40, |_, _| 6);
        editor.sync_diagnostic_lines();
        let snap = editor.render_snapshot("NORMAL", None, None);
        black_box(snap);
    }
    let edit_total = t2.elapsed();

    println!(
        "Diagnostic lines benchmark ({LINES} lines, {PLUGIN_DIAGS} plugin + {LSP_DIAGS} LSP diags, {TABS} tabs):"
    );
    report(
        "Steady-state frames (sync + render_snapshot)",
        steady_total,
        STEADY_FRAMES,
    );
    report(
        "Steady-state sync_diagnostic_lines only",
        sync_only_total,
        STEADY_FRAMES,
    );
    report(
        "Edit frames (edit + sync + render_snapshot)",
        edit_total,
        EDIT_FRAMES,
    );
}
