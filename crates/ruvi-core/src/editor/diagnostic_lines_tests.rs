use super::*;
use crate::diagnostics::{DiagnosticSeverity, PLUGIN_SERVER_PREFIX};
use crate::editor::EditorState;

const WIDTH: usize = 30;
const TABSTOP: usize = 4;
const TEXT: &str = "owns = [\n    \"a.rs\",\n]\n";

fn found_with(
    start: usize,
    severity: DiagnosticSeverity,
    message: &str,
    server: &str,
) -> Diagnostic {
    Diagnostic {
        range: start..start + 1,
        severity,
        message: message.to_owned(),
        source: None,
        code: None,
        server: server.to_owned(),
    }
}

fn found(start: usize, message: &str, server: &str) -> Diagnostic {
    found_with(start, DiagnosticSeverity::Error, message, server)
}

fn under_with(
    severity: DiagnosticSeverity,
    message: &str,
    server: &str,
    width: usize,
) -> BTreeMap<BufferRow, Vec<String>> {
    let mut editor = EditorState::new();
    let id = editor.open_text(TEXT, None);
    let buf = editor.buffer(id).unwrap();
    let at = TEXT.find('"').unwrap();
    lines_under(
        &[found_with(at, severity, message, server)],
        buf,
        (width, TABSTOP),
    )
    .into_iter()
    .map(|(row, lines)| (row, lines.into_iter().map(|line| line.text).collect()))
    .collect()
}

fn under(message: &str, server: &str, width: usize) -> BTreeMap<BufferRow, Vec<String>> {
    under_with(DiagnosticSeverity::Error, message, server, width)
}

#[test]
fn a_message_goes_under_its_line_and_wraps_to_the_window() {
    let server = format!("{PLUGIN_SERVER_PREFIX}harness");
    let lines = under("two tasks can't own the same code", &server, WIDTH);
    assert_eq!(
        lines[&BufferRow(2)],
        ["╰─ E: two tasks can't own", "      the same code"]
    );
}

#[test]
fn severities_have_distinct_non_color_prefixes() {
    let server = format!("{PLUGIN_SERVER_PREFIX}harness");
    for (severity, expected) in [
        (DiagnosticSeverity::Error, "╰─ E: msg"),
        (DiagnosticSeverity::Warn, "╰─ W: msg"),
        (DiagnosticSeverity::Info, "╰─ I: msg"),
        (DiagnosticSeverity::Hint, "╰─ H: msg"),
    ] {
        let lines = under_with(severity, "msg", &server, WIDTH);
        assert_eq!(lines[&BufferRow(2)], [expected]);
    }
}

#[test]
fn narrow_splits_wrap_without_clipping_and_drop_lead_when_tight() {
    let server = format!("{PLUGIN_SERVER_PREFIX}harness");
    // Below 23 columns (old MIN_TEXT + LEAD): indent resets to 0 and text wraps to fit 14 cols.
    let mid = under("alpha beta gamma", &server, 14);
    assert_eq!(
        mid[&BufferRow(2)],
        ["╰─ E: alpha", "      beta", "      gamma"]
    );
    assert!(mid[&BufferRow(2)].iter().all(|l| l.width() <= 14));

    // Narrower than full lead (6 cols): drops LEAD so the severity prefix stays visible.
    let tight = under_with(DiagnosticSeverity::Warn, "ab cd", &server, 5);
    assert_eq!(tight[&BufferRow(2)], ["W: ab", "   cd"]);
    assert!(tight[&BufferRow(2)].iter().all(|l| l.width() <= 5));
}

#[test]
fn a_language_server_keeps_its_place_after_the_line() {
    assert!(under("wrong", "rust-analyzer", WIDTH).is_empty());
}

#[test]
fn a_long_message_has_a_limit_and_shows_invisible_characters() {
    let server = format!("{PLUGIN_SERVER_PREFIX}harness");
    let lines = under(&"a\u{202E}b\n".repeat(20), &server, WIDTH);
    let lines = &lines[&BufferRow(2)];
    assert_eq!(lines.len(), MAX_LINES);
    assert_eq!(lines[0], "╰─ E: a<U+202E>b");
}

#[test]
fn a_word_longer_than_the_line_is_cut_into_lines() {
    assert_eq!(wrap("abcdefgh ij", 3), ["abc", "def", "gh", "ij"]);
}

#[test]
fn wrap_into_stops_early_at_max_lines() {
    let mut out = Vec::new();
    wrap_into("abcdefgh ij klmnop qrstuv", 3, 2, &mut out);
    assert_eq!(out, ["abc", "def"]);

    let mut zero = Vec::new();
    wrap_into("anything here", 10, 0, &mut zero);
    assert_eq!(zero, Vec::<String>::new());

    // Multi-word line capped at 2 lines matches full wrap truncated to 2.
    let text = "one two three four five six seven eight";
    let mut capped = Vec::new();
    wrap_into(text, 8, 2, &mut capped);
    assert_eq!(capped, wrap(text, 8)[..2]);
}

#[test]
fn plugin_generation_tracks_only_plugin_mutations() {
    use std::collections::BTreeSet;

    use crate::coords::ByteIdx;
    use crate::editor::BufferId;
    use crate::tx::{ChangeSet, Edit, Transaction, TxOrigin};

    let mut buf1 = Buffer::from_text("alpha\nbeta\n");
    let buf2 = Buffer::from_text("gamma\n");
    let mut store = DiagnosticStore::default();
    let id1 = BufferId(1);
    let id2 = BufferId(2);
    assert_eq!(store.plugin_generation(), 0);

    // LSP-only publish does not bump plugin_generation.
    assert!(store.publish(
        id1,
        "rust-analyzer",
        buf1.version(),
        vec![found(0, "lsp err", "rust-analyzer")],
        &buf1,
    ));
    assert_eq!(store.plugin_generation(), 0);

    // Plugin publish bumps plugin_generation.
    assert!(store.publish(
        id1,
        "plugin:a",
        buf1.version(),
        vec![found(0, "plug err", "plugin:a")],
        &buf1,
    ));
    let g1 = store.plugin_generation();
    assert!(g1 > 0);

    // Editing and rebasing a buffer with a plugin set bumps plugin_generation.
    let changes = ChangeSet::single(Edit::new(ByteIdx(0), ByteIdx(0), "// "), buf1.rope()).unwrap();
    buf1.commit(Transaction::new(changes, None, None, None, TxOrigin::User))
        .unwrap();
    store.rebase_buffer(id1, &buf1);
    let g2 = store.plugin_generation();
    assert!(g2 > g1);

    // Rebasing when already at current version is a no-op.
    store.rebase_buffer(id1, &buf1);
    assert_eq!(store.plugin_generation(), g2);

    // Clearing an LSP server does not bump plugin_generation.
    store.clear_server("rust-analyzer");
    assert_eq!(store.plugin_generation(), g2);

    // Clearing a plugin server bumps plugin_generation.
    store.clear_server("plugin:a");
    let g3 = store.plugin_generation();
    assert!(g3 > g2);

    // Publishing empty for an absent plugin server does not bump.
    assert!(store.publish(id1, "plugin:a", buf1.version(), Vec::new(), &buf1));
    assert_eq!(store.plugin_generation(), g3);

    // retain_buffers bumps only when a plugin set is removed.
    assert!(store.publish(
        id2,
        "rust-analyzer",
        buf2.version(),
        vec![found(0, "lsp2", "rust-analyzer")],
        &buf2,
    ));
    store.retain_buffers(&BTreeSet::from([id1]));
    assert_eq!(store.plugin_generation(), g3);

    assert!(store.publish(
        id2,
        "plugin:b",
        buf2.version(),
        vec![found(0, "plug2", "plugin:b")],
        &buf2,
    ));
    let g4 = store.plugin_generation();
    assert!(g4 > g3);
    store.retain_buffers(&BTreeSet::from([id1]));
    let g5 = store.plugin_generation();
    assert!(g5 > g4);

    // retain_plugins bumps when a stopped plugin is removed.
    assert!(store.publish(
        id1,
        "plugin:c",
        buf1.version(),
        vec![found(0, "plug3", "plugin:c")],
        &buf1,
    ));
    let g6 = store.plugin_generation();
    assert!(store.retain_plugins(&BTreeSet::new()));
    assert!(store.plugin_generation() > g6);
}

#[test]
fn plugin_diagnostics_for_buffer_skips_lsp_and_preserves_order() {
    let buf = Buffer::from_text("one\ntwo\nthree\n");
    let mut store = DiagnosticStore::default();
    let id = crate::editor::BufferId(1);
    let v = buf.version();

    store.publish(
        id,
        "rust-analyzer",
        v,
        vec![found(0, "lsp", "rust-analyzer")],
        &buf,
    );
    store.publish(id, "plugin:b", v, vec![found(4, "b", "plugin:b")], &buf);
    store.publish(id, "plugin:a", v, vec![found(0, "a", "plugin:a")], &buf);
    store.publish(id, "zls", v, vec![found(8, "zls", "zls")], &buf);

    let plugin_only = store.plugin_diagnostics_for_buffer(id, &buf);
    let filtered: Vec<_> = store
        .for_buffer(id, &buf)
        .into_iter()
        .filter(Diagnostic::from_plugin)
        .collect();
    assert_eq!(plugin_only, filtered);
    assert_eq!(plugin_only.len(), 2);
}

#[test]
fn cache_reuses_arc_and_ignores_lsp_only_updates() {
    let mut editor = EditorState::new();
    let id = editor.open_text(TEXT, None);
    editor.switch_buffer(id);
    editor.sync_visible_viewports(80, 24, |_, _| 4);

    let v = editor.buffer(id).unwrap().version();
    let at = TEXT.find('"').unwrap();
    assert!(editor.publish_diagnostics(
        id,
        "plugin:demo",
        v,
        vec![found(at, "plugin msg", "plugin:demo")],
    ));

    editor.sync_diagnostic_lines();
    let wid = editor.active_window_id();
    let first_arc = Arc::clone(&editor.windows[&wid].diagnostic_lines);
    assert!(!first_arc.is_empty());

    // Repeated sync with unchanged state preserves the exact Arc pointer.
    editor.sync_diagnostic_lines();
    assert!(Arc::ptr_eq(
        &first_arc,
        &editor.windows[&wid].diagnostic_lines
    ));

    // Publishing and clearing LSP diagnostics does not invalidate the cache.
    assert!(editor.publish_diagnostics(
        id,
        "rust-analyzer",
        v,
        vec![found(at, "lsp msg", "rust-analyzer")],
    ));
    editor.sync_diagnostic_lines();
    assert!(Arc::ptr_eq(
        &first_arc,
        &editor.windows[&wid].diagnostic_lines
    ));

    assert!(editor.publish_diagnostics(id, "rust-analyzer", v, Vec::new()));
    editor.sync_diagnostic_lines();
    assert!(Arc::ptr_eq(
        &first_arc,
        &editor.windows[&wid].diagnostic_lines
    ));
}

#[test]
fn cache_invalidates_on_edit_switch_resize_tabstop_and_clear() {
    use crate::coords::ByteIdx;
    use crate::tx::{ChangeSet, Edit, Transaction, TxOrigin};

    let mut editor = EditorState::new();
    let id1 = editor.open_text("\tlet x = 1;\n", None);
    let id2 = editor.open_text("other\n", None);
    editor.switch_buffer(id1);
    editor.sync_visible_viewports(80, 24, |_, _| 4);

    let v1 = editor.buffer(id1).unwrap().version();
    assert!(editor.publish_diagnostics(
        id1,
        "plugin:demo",
        v1,
        vec![found(
            1,
            "a message long enough to wrap when narrow",
            "plugin:demo"
        )],
    ));
    editor.sync_diagnostic_lines();
    let wid = editor.active_window_id();
    let arc_initial = Arc::clone(&editor.windows[&wid].diagnostic_lines);
    assert_eq!(arc_initial[&BufferRow(1)].len(), 1);

    // Changing tabstop at wide viewport invalidates cache and updates indent.
    editor.windows.get_mut(&wid).unwrap().options.tabstop = 4;
    editor.sync_diagnostic_lines();
    let arc_tabstop = Arc::clone(&editor.windows[&wid].diagnostic_lines);
    assert!(!Arc::ptr_eq(&arc_initial, &arc_tabstop));
    assert_eq!(
        arc_tabstop[&BufferRow(1)][0].kind,
        VirtualLineKind::Diagnostic {
            indent: 4,
            lead: 3,
            width: 44,
            severity: DiagnosticSeverity::Error,
        }
    );

    // Narrow viewport resize invalidates cache and wraps into multiple lines.
    editor.sync_visible_viewports(28, 24, |_, _| 4);
    editor.sync_diagnostic_lines();
    let arc_narrow = Arc::clone(&editor.windows[&wid].diagnostic_lines);
    assert!(!Arc::ptr_eq(&arc_tabstop, &arc_narrow));
    assert!(arc_narrow[&BufferRow(1)].len() > 1);

    // Buffer edit invalidates cache and moves diagnostic to the next row.
    {
        let buf = editor.buffer_mut(id1).unwrap();
        let changes =
            ChangeSet::single(Edit::new(ByteIdx(0), ByteIdx(0), "\n"), buf.rope()).unwrap();
        buf.commit(Transaction::new(changes, None, None, None, TxOrigin::User))
            .unwrap();
    }
    editor.sync_diagnostic_lines();
    assert!(
        editor.windows[&wid]
            .diagnostic_lines
            .contains_key(&BufferRow(2))
    );

    // Switching buffer invalidates cache and clears diagnostic lines.
    editor.switch_buffer(id2);
    editor.sync_diagnostic_lines();
    assert!(editor.windows[&wid].diagnostic_lines.is_empty());

    // Switching back restores lines, and clearing plugin diagnostics removes them.
    editor.switch_buffer(id1);
    editor.sync_diagnostic_lines();
    assert!(!editor.windows[&wid].diagnostic_lines.is_empty());
    let v_now = editor.buffer(id1).unwrap().version();
    assert!(editor.publish_diagnostics(id1, "plugin:demo", v_now, Vec::new()));
    editor.sync_diagnostic_lines();
    assert!(editor.windows[&wid].diagnostic_lines.is_empty());
}

#[test]
fn hidden_tab_skips_rebuild_until_activated_or_peeked() {
    let mut editor = EditorState::new();
    let id1 = editor.open_text("first\n", None);
    editor.switch_buffer(id1);
    let tab1 = editor.active_tab_id();
    let win1 = editor.active_window_id();
    editor.sync_visible_viewports(80, 24, |_, _| 4);

    let tab2 = editor.new_tab();
    let id2 = editor.open_text("second\n", None);
    editor.switch_buffer(id2);
    let win2 = editor.active_window_id();
    editor.sync_visible_viewports(80, 24, |_, _| 4);

    // Publish plugin diagnostic for tab1's buffer while tab2 is active.
    let v1 = editor.buffer(id1).unwrap().version();
    assert!(editor.publish_diagnostics(
        id1,
        "plugin:demo",
        v1,
        vec![found(0, "tab1 err", "plugin:demo")],
    ));
    editor.sync_diagnostic_lines();
    assert!(editor.windows[&win1].diagnostic_lines.is_empty());
    assert!(editor.windows[&win2].diagnostic_lines.is_empty());

    // Peeking tab1 via with_tab_shown updates tab1 on demand.
    editor.with_tab_shown(tab1, |ed| {
        ed.sync_diagnostic_lines();
    });
    assert!(!editor.windows[&win1].diagnostic_lines.is_empty());

    // Publish another update for tab1 while tab2 is active; tab1 stays stale.
    assert!(editor.publish_diagnostics(
        id1,
        "plugin:demo",
        v1,
        vec![found(0, "tab1 updated", "plugin:demo")],
    ));
    editor.sync_diagnostic_lines();
    assert_eq!(
        editor.windows[&win1].diagnostic_lines[&BufferRow(1)][0].text,
        "╰─ E: tab1 err"
    );

    // Activating tab1 rebuilds immediately.
    assert!(editor.switch_tab(tab1));
    editor.sync_diagnostic_lines();
    assert_eq!(
        editor.windows[&win1].diagnostic_lines[&BufferRow(1)][0].text,
        "╰─ E: tab1 updated"
    );
    assert_ne!(tab1, tab2);
}

#[test]
fn render_snapshot_slices_diagnostic_lines_to_visible_rows_including_eof() {
    use std::fmt::Write as _;

    use crate::coords::CharIdx;

    let mut text = String::new();
    for i in 0..40 {
        if i > 0 {
            text.push('\n');
        }
        let _ = write!(text, "line {i:02}");
    }
    let mut editor = EditorState::new();
    let id = editor.open_text(&text, None);
    editor.switch_buffer(id);
    // Small terminal: 10 rows total (leaving 8 text rows: 0..8).
    editor.sync_visible_viewports(60, 10, |_, _| 4);

    let (v, diags) = {
        let rope = editor.buffer(id).unwrap().rope();
        let last_line = rope.len_lines() - 1;
        let items = vec![
            found(rope.line_to_byte(0), "row 0", "plugin:demo"),
            found(rope.line_to_byte(7), "last visible row", "plugin:demo"),
            found(rope.line_to_byte(20), "row 20", "plugin:demo"),
            found(rope.line_to_byte(last_line), "eof row", "plugin:demo"),
        ];
        (editor.buffer(id).unwrap().version(), items)
    };
    assert!(editor.publish_diagnostics(id, "plugin:demo", v, diags));
    editor.sync_diagnostic_lines();

    // At top of file: row 0 (BufferRow(1)) and last visible row 7 (BufferRow(8))
    // are visible; row 20 and EOF are sliced out.
    let snap_top = editor.render_snapshot("NORMAL", None, None);
    let vlines_top = &snap_top.windows[0].virtual_lines;
    assert!(vlines_top.contains_key(&BufferRow(1)));
    assert!(vlines_top.contains_key(&BufferRow(8)));
    assert!(!vlines_top.contains_key(&BufferRow(21)));

    // Move cursor to the last line (EOF): EOF diagnostic at BufferRow(last_line + 1) is included.
    let last_line = editor.buffer(id).unwrap().rope().len_lines() - 1;
    let eof_char = editor.buffer(id).unwrap().rope().line_to_char(last_line);
    editor.set_cursor(CharIdx(eof_char));
    editor.sync_visible_viewports(60, 10, |_, _| 4);
    editor.sync_diagnostic_lines();

    let snap_eof = editor.render_snapshot("NORMAL", None, None);
    let vlines_eof = &snap_eof.windows[0].virtual_lines;
    assert!(!vlines_eof.contains_key(&BufferRow(1)));
    assert!(vlines_eof.contains_key(&BufferRow(last_line + 1)));
}
