//! Colors of visible rows that take more than one frame.

use super::*;

/// A frame never waits for colors: without time left, rows stay plain.
#[test]
fn rows_past_the_query_budget_stay_plain() {
    let (_tmp, registry) = registry();
    let (mut editor, _id) = editor_with("{ \"a\": 1 }\n", "/x/plain.json");
    editor.set_grammar_registry(registry);
    editor.sync_visible_viewports(80, 3, |_, _| 0);
    while editor.sync_syntax(BUDGET) {}
    editor.syntax_map.query_budget = Duration::ZERO;
    assert_eq!(groups_on_row(&editor, 0), []);
    assert!(editor.syntax_pending());
    editor.syntax_map.query_budget = BUDGET;
    assert_ne!(groups_on_row(&editor, 0), []);
}

/// Rows that a frame had no time for get their colors in the next frames,
/// without a key, and the frames stop once every row has them.
#[test]
fn rows_past_the_query_budget_are_colored_in_the_next_frames() {
    const ROWS: usize = 40;
    let (_tmp, registry) = registry();
    let row = format!("[{}0],\n", "12, true, ".repeat(100));
    let (mut editor, _id) = editor_with(&format!("[\n{}1]\n", row.repeat(ROWS)), "/x/big.json");
    editor.set_grammar_registry(Arc::clone(&registry));
    editor.sync_visible_viewports(80, 50, |_, _| 0);
    while editor.sync_syntax(BUDGET) {}
    let wanted = editor.render_snapshot("NORMAL", None, None).windows[0]
        .syntax_highlights
        .clone();
    assert!(wanted.len() > 1);

    // The same grammars again: nothing is colored yet.
    editor.set_grammar_registry(registry);
    editor.syntax_map.query_budget = Duration::from_millis(1);

    let mut frames = 0;
    loop {
        editor.sync_syntax(BUDGET);
        let snap = editor.render_snapshot("NORMAL", None, None);
        frames += 1;
        if !editor.syntax_pending() {
            assert_eq!(snap.windows[0].syntax_highlights, wanted);
            break;
        }
        assert!(frames < 10_000, "the frames never stop");
    }
    assert!(frames > 1, "one frame had time for every row");
}
