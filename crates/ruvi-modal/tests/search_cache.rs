#![forbid(unsafe_code)]
//! Regression tests for versioned search caching and visible-row snapshot highlight slicing.

use std::time::Instant;

use ruvi_core::coords::BufferRow;
use ruvi_core::editor::EditorState;
use ruvi_modal::{KeyCode, KeyModifiers, KeyPress, ModalEngine, ScopeContext};

fn send(modal: &mut ModalEngine, editor: &mut EditorState, key: KeyPress) {
    let actions = modal.handle_key(key, &ScopeContext::new(editor.active_buffer_id()));
    for action in actions {
        modal.execute_action(action, editor).unwrap();
    }
}

fn send_str(modal: &mut ModalEngine, editor: &mut EditorState, s: &str) {
    for ch in s.chars() {
        send(modal, editor, KeyPress::char(ch));
    }
}

fn enter() -> KeyPress {
    KeyPress {
        code: KeyCode::Enter,
        modifiers: KeyModifiers::NONE,
    }
}

fn esc() -> KeyPress {
    KeyPress {
        code: KeyCode::Esc,
        modifiers: KeyModifiers::NONE,
    }
}

#[test]
fn incsearch_scans_once_per_pattern_and_commit_reuses_cache() {
    let mut editor = EditorState::new();
    editor.open_text("alpha foo beta\ngamma foo delta\nepsilon foo zeta\n", None);
    let mut modal = ModalEngine::new();

    send(&mut modal, &mut editor, KeyPress::char('/'));
    let s0 = modal.search_cache_stats();
    assert_eq!(s0.scans, 0);

    // Typing 'f', 'o', 'o' performs exactly 1 scan and 1 projection per changed pattern
    // (previously 2 scans per keystroke).
    send(&mut modal, &mut editor, KeyPress::char('f'));
    let s1 = modal.search_cache_stats();
    assert_eq!(s1.scans, 1, "expected 1 scan for `f`, not 2");
    assert_eq!(s1.projections, 1);

    send(&mut modal, &mut editor, KeyPress::char('o'));
    let s2 = modal.search_cache_stats();
    assert_eq!(s2.scans, 2, "expected 1 scan for `fo`, not 2");
    assert_eq!(s2.projections, 2);

    send(&mut modal, &mut editor, KeyPress::char('o'));
    let s3 = modal.search_cache_stats();
    assert_eq!(s3.scans, 3, "expected 1 scan for `foo`, not 2");
    assert_eq!(s3.projections, 3);

    // Committing `/foo<CR>` on the unchanged buffer hits the cache populated by incsearch.
    send(&mut modal, &mut editor, enter());
    let s4 = modal.search_cache_stats();
    assert_eq!(s4.scans, 3, "committing incsearch should not rescan");
    assert_eq!(
        s4.projections, 3,
        "committing incsearch should reuse highlights"
    );
    assert!(s4.hits > s3.hits);
}

#[test]
fn repeat_n_and_big_n_hit_cache_with_zero_scans_until_buffer_edits() {
    let mut editor = EditorState::new();
    editor.open_text("one needle\ntwo needle\nthree needle\nfour needle\n", None);
    let mut modal = ModalEngine::new();

    send(&mut modal, &mut editor, KeyPress::char('/'));
    send_str(&mut modal, &mut editor, "needle");
    send(&mut modal, &mut editor, enter());

    let after_commit = modal.search_cache_stats();
    let initial_version = editor.active_buffer().version();

    // Repeat `n`, `N`, `2n` on unchanged buffer: zero new scans, zero new projections.
    for key in ['n', 'n', 'N', 'n'] {
        send(&mut modal, &mut editor, KeyPress::char(key));
    }
    send_str(&mut modal, &mut editor, "2n");

    let after_repeats = modal.search_cache_stats();
    assert_eq!(
        after_repeats.scans, after_commit.scans,
        "repeat searches on unchanged buffer must not rescan"
    );
    assert_eq!(
        after_repeats.projections, after_commit.projections,
        "repeat searches on unchanged buffer must reuse projected highlights"
    );
    assert!(
        after_repeats.hits >= after_commit.hits + 10,
        "expected cache hits on repeat_last + sync_search_highlights"
    );

    // Editing the buffer increments Buffer::version() and invalidates the cache.
    send(&mut modal, &mut editor, KeyPress::char('i'));
    send(&mut modal, &mut editor, KeyPress::char('x'));
    send(&mut modal, &mut editor, esc());
    assert_ne!(editor.active_buffer().version(), initial_version);

    send(&mut modal, &mut editor, KeyPress::char('n'));
    let after_edit_repeat = modal.search_cache_stats();
    assert_eq!(
        after_edit_repeat.scans,
        after_repeats.scans + 1,
        "buffer edit must invalidate search cache and trigger one fresh scan"
    );
    assert_eq!(after_edit_repeat.projections, after_repeats.projections + 1);

    // Subsequent `n` after the post-edit scan hits cache again.
    send(&mut modal, &mut editor, KeyPress::char('n'));
    assert_eq!(
        modal.search_cache_stats().scans,
        after_edit_repeat.scans,
        "second repeat after edit must hit cache again"
    );
}

#[test]
fn cache_invalidates_on_options_change_buffer_switch_and_nohlsearch() {
    let mut editor = EditorState::new();
    editor.open_text("foo FOO foo\n", None);
    let mut modal = ModalEngine::new();

    send(&mut modal, &mut editor, KeyPress::char('/'));
    send_str(&mut modal, &mut editor, "foo");
    send(&mut modal, &mut editor, enter());
    assert_eq!(editor.search_matches().0[&BufferRow(0)].len(), 3);
    let before_opt = modal.search_cache_stats();

    // `:set noignorecase` changes SearchOptions -> cache invalidates on next `n`.
    send(&mut modal, &mut editor, KeyPress::char(':'));
    send_str(&mut modal, &mut editor, "set noignorecase");
    send(&mut modal, &mut editor, enter());
    send(&mut modal, &mut editor, KeyPress::char('n'));
    let after_opt = modal.search_cache_stats();
    assert_eq!(after_opt.scans, before_opt.scans + 1);
    assert_eq!(editor.search_matches().0[&BufferRow(0)].len(), 2);

    // `:nohlsearch` clears highlights in editor and cached highlight projection.
    send(&mut modal, &mut editor, KeyPress::char(':'));
    send_str(&mut modal, &mut editor, "nohlsearch");
    send(&mut modal, &mut editor, enter());
    assert!(editor.search_matches().0.is_empty());

    // Pressing `n` re-enables hlsearch and re-projects highlights without rescanning matches.
    let before_rehl = modal.search_cache_stats();
    send(&mut modal, &mut editor, KeyPress::char('n'));
    let after_rehl = modal.search_cache_stats();
    assert_eq!(after_rehl.scans, before_rehl.scans);
    assert_eq!(after_rehl.projections, before_rehl.projections + 1);
    assert_eq!(editor.search_matches().0[&BufferRow(0)].len(), 2);

    // Switching to another buffer with a different BufferId invalidates the cache.
    let buf2 = editor.open_text("foo only_one\n", None);
    let _ = buf2;
    let before_buf2 = modal.search_cache_stats();
    send(&mut modal, &mut editor, KeyPress::char('n'));
    let after_buf2 = modal.search_cache_stats();
    assert_eq!(after_buf2.scans, before_buf2.scans + 1);
    assert_eq!(editor.search_matches().0[&BufferRow(0)].len(), 1);
}

#[test]
fn render_snapshot_slices_search_highlights_to_visible_rows_with_global_counts() {
    let mut text = String::new();
    for i in 0..500usize {
        use std::fmt::Write;
        let _ = writeln!(text, "line {i:03} target_word end");
    }

    let mut editor = EditorState::new();
    editor.open_text(&text, None);
    editor.sync_visible_viewports(80, 22, |_, _| 5);
    let mut modal = ModalEngine::new();

    send(&mut modal, &mut editor, KeyPress::char('/'));
    send_str(&mut modal, &mut editor, "target_word");
    send(&mut modal, &mut editor, enter());

    // Full match map is still available via `EditorState::search_matches()`.
    assert_eq!(editor.search_matches().0.len(), 500);

    // Snapshot only clones rows intersecting the visible viewport (~20 rows, far less than 500).
    let snap = editor.render_snapshot("NORMAL", None, None);
    let win = &snap.windows[0];
    assert!(
        win.search_highlights.len() <= 25,
        "expected only visible row highlights, got {}",
        win.search_highlights.len()
    );
    assert!(
        !win.search_highlights.contains_key(&BufferRow(250)),
        "off-screen row 250 must not be cloned into RenderSnapshot"
    );
    // Global match count reflects all 500 matches across the buffer.
    assert_eq!(win.search_match_count, Some((1, 500)));

    // Jump 200 matches forward (`200n`) and sync viewport -> visible rows shift and count updates.
    send_str(&mut modal, &mut editor, "200n");
    editor.sync_visible_viewports(80, 22, |_, _| 5);
    let snap2 = editor.render_snapshot("NORMAL", None, None);
    let win2 = &snap2.windows[0];
    assert!(
        win2.search_highlights.len() <= 25,
        "expected bounded visible highlights after scroll, got {}",
        win2.search_highlights.len()
    );
    assert!(!win2.search_highlights.contains_key(&BufferRow(0)));
    assert_eq!(win2.search_match_count, Some((201, 500)));
}

#[test]
#[ignore = "manual 5 MB performance benchmark; run with --release -- --ignored --nocapture"]
fn bench_search_5mb() {
    let mut text = String::with_capacity(5_400_000);
    for i in 0..56_000usize {
        if i % 4 == 0 {
            text.push_str("alpha beta gamma needle_token delta epsilon zeta eta theta iota kappa lambda mu nu xi omicron\n");
        } else {
            text.push_str("alpha beta gamma plain_word_x delta epsilon zeta eta theta iota kappa lambda mu nu xi omicron\n");
        }
    }
    assert!(text.len() >= 5_000_000);

    let mut editor = EditorState::new();
    editor.open_text(&text, None);
    editor.sync_visible_viewports(120, 40, |_, _| 6);
    let mut modal = ModalEngine::new();

    let mut inc_samples = Vec::with_capacity(25);
    let tail = ['t', 'o', 'k', 'e', 'n'];
    for _ in 0..5 {
        send(&mut modal, &mut editor, KeyPress::char('/'));
        send_str(&mut modal, &mut editor, "needle_");
        for next_ch in tail {
            let t0 = Instant::now();
            send(&mut modal, &mut editor, KeyPress::char(next_ch));
            inc_samples.push(t0.elapsed().as_nanos());
        }
        send(&mut modal, &mut editor, enter());
    }

    let mut repeat_samples = Vec::with_capacity(50);
    for _ in 0..50 {
        let t0 = Instant::now();
        send(&mut modal, &mut editor, KeyPress::char('n'));
        repeat_samples.push(t0.elapsed().as_nanos());
    }

    let mut snap_samples = Vec::with_capacity(100);
    for _ in 0..100 {
        let t0 = Instant::now();
        let snap = editor.render_snapshot("NORMAL", None, None);
        std::hint::black_box(&snap);
        snap_samples.push(t0.elapsed().as_nanos());
    }

    let pct = |samples: &mut [u128], p: usize| -> f64 {
        samples.sort_unstable();
        let idx = ((samples.len() - 1) * p) / 100;
        #[expect(clippy::cast_precision_loss, reason = "benchmark reporting only")]
        let us = samples[idx] as f64 / 1000.0;
        us
    };

    let inc_p50 = pct(&mut inc_samples, 50);
    let inc_p99 = pct(&mut inc_samples, 99);
    let rep_p50 = pct(&mut repeat_samples, 50);
    let rep_p99 = pct(&mut repeat_samples, 99);
    let snap_p50 = pct(&mut snap_samples, 50);
    let snap_p99 = pct(&mut snap_samples, 99);

    eprintln!(
        "BENCH buffer_bytes={} matches_rows={} stats={:?}",
        text.len(),
        editor.search_matches().0.len(),
        modal.search_cache_stats()
    );
    eprintln!(
        "incsearch_keystroke: p50={inc_p50:.1} us ({:.3} ms), p99={inc_p99:.1} us ({:.3} ms)",
        inc_p50 / 1000.0,
        inc_p99 / 1000.0
    );
    eprintln!(
        "repeat_n:            p50={rep_p50:.1} us ({:.3} ms), p99={rep_p99:.1} us ({:.3} ms)",
        rep_p50 / 1000.0,
        rep_p99 / 1000.0
    );
    eprintln!(
        "render_snapshot:     p50={snap_p50:.1} us ({:.3} ms), p99={snap_p99:.1} us ({:.3} ms)",
        snap_p50 / 1000.0,
        snap_p99 / 1000.0
    );
}
