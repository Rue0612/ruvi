//! Tests for how the choice dialog is drawn, and which of it the user saw.

use super::*;
use ruvi_core::overlays::{DialogInput, DialogOutcome};

fn row_text(grid: &CellGrid, row: u16) -> String {
    grid.row_raw_text(row)
}

#[test]
fn a_tiny_terminal_draws_nothing_and_does_not_panic() {
    for (w, h) in [(0, 0), (2, 2), (3, 4), (10, 3)] {
        render_dialog(&dialog(), &mut CellGrid::new(w, h), &UiTheme::default());
    }
}

fn dialog() -> DialogSnapshot {
    DialogSnapshot::new(
        "Trust this folder?",
        vec![
            "The language server taplo wants to start in /home/rue/Projetos/ruvi.".into(),
            "It can run code from this folder.".into(),
        ],
        vec![
            DialogChoice::new("Trust", Some('y')),
            DialogChoice::new("Not now", Some('n')),
        ],
        1,
    )
}

fn screen(grid: &CellGrid) -> Vec<String> {
    (0..grid.height()).map(|r| row_text(grid, r)).collect()
}

#[test]
fn the_dialog_is_centered_with_its_question_and_answers() {
    let theme = UiTheme::default();
    let mut grid = CellGrid::new(100, 30);
    render_dialog(&dialog(), &mut grid, &theme);
    let text = screen(&grid);
    let top = text.iter().position(|l| l.contains('╭')).unwrap();
    let bottom = text.iter().position(|l| l.contains('╰')).unwrap();
    // Vertically centered: as many free rows above as below (± 1).
    assert!(top.abs_diff(29 - bottom) <= 1, "{top} {bottom}");
    assert!(text[top].contains("Trust this folder?"));
    assert!(text[top + 1].contains("The language server taplo wants to start in"));
    assert!(text[top + 2].contains("/home/rue/Projetos/ruvi."));
    assert!(text[top + 4].contains("It can run code"));
    let trust = &text[top + 6];
    let not_now = &text[top + 7];
    assert!(trust.contains("  Trust"), "{trust:?}");
    assert!(
        trust
            .trim_end()
            .trim_end_matches('│')
            .trim_end()
            .ends_with('y')
    );
    assert!(not_now.contains("❯ Not now"), "{not_now:?}");
    assert!(text[bottom - 1].contains("j/k move · Enter choose · Esc cancel"));
    // Horizontally centered.
    let left = text[top].chars().position(|c| c == '╭').unwrap();
    let right = text[top].chars().position(|c| c == '╮').unwrap();
    assert!(left.abs_diff(99 - right) <= 1, "{left} {right}");
}

#[test]
fn the_selected_answer_is_highlighted_with_theme_colors() {
    let theme = UiTheme::default();
    let mut d = dialog();
    d.selected = 1;
    let mut grid = CellGrid::new(100, 30);
    render_dialog(&d, &mut grid, &theme);
    let text = screen(&grid);
    let not_now_row = text.iter().position(|l| l.contains("Not now")).unwrap();
    let trust_row = not_now_row - 1;
    assert!(text[trust_row].contains("  Trust"), "{:?}", text[trust_row]);
    assert!(text[not_now_row].contains("❯ Not now"));
    let at = |row: usize, needle: char| {
        let col = text[row].chars().position(|c| c == needle).unwrap();
        grid.get(u16::try_from(row).unwrap(), u16::try_from(col).unwrap())
            .unwrap()
            .clone()
    };
    assert_eq!(at(not_now_row, 'N').bg, theme.dialog_selected_bg);
    assert_eq!(at(trust_row, 'T').bg, theme.float_bg);
    assert_eq!(at(not_now_row, '❯').fg, theme.dialog_key_fg);
    let shortcut = text[trust_row]
        .trim_end()
        .trim_end_matches('│')
        .trim_end()
        .chars()
        .count()
        - 1;
    let cell = grid
        .get(
            u16::try_from(trust_row).unwrap(),
            u16::try_from(shortcut).unwrap(),
        )
        .unwrap();
    assert_eq!(cell.fg, theme.dialog_key_fg);
}

#[test]
fn a_click_hits_the_answer_drawn_under_it() {
    let theme = UiTheme::default();
    let d = dialog();
    let mut grid = CellGrid::new(100, 30);
    render_dialog(&d, &mut grid, &theme);
    let text = screen(&grid);
    let trust_row = text.iter().position(|l| l.contains("  Trust")).unwrap();
    let not_now_row = text.iter().position(|l| l.contains("Not now")).unwrap();
    let col = u16::try_from(text[trust_row].chars().position(|c| c == 'T').unwrap()).unwrap();
    let hit = |row: usize, col: u16| dialog_hit_test(&d, 100, 30, u16::try_from(row).unwrap(), col);
    assert_eq!(hit(trust_row, col), Some(0));
    assert_eq!(hit(not_now_row, col), Some(1));
    assert_eq!(
        hit(trust_row - 2, col),
        None,
        "the question is not an answer"
    );
    assert_eq!(hit(trust_row, 0), None, "outside the dialog");
}

#[test]
fn a_short_screen_keeps_the_answers() {
    let theme = UiTheme::default();
    let d = dialog();
    let mut grid = CellGrid::new(40, 6);
    render_dialog(&d, &mut grid, &theme);
    let text = screen(&grid).join("\n");
    assert!(text.contains("Trust") && text.contains("Not now"), "{text}");
}

#[test]
fn a_long_path_wraps_inside_the_dialog() {
    let long = format!("/{}", "a".repeat(150));
    assert!(wrap(&long, 64).iter().all(|l| width(l) <= 64));
    assert_eq!(wrap(&long, 64).concat(), long);
    assert_eq!(wrap("one two three", 7), ["one two", "three"]);
    assert_eq!(wrap("", 10), [""]);
}

/// A dialog whose question has `lines` numbered lines, like a long command.
fn long_dialog(lines: usize) -> DialogSnapshot {
    let text = (0..lines).map(|n| format!("line{n:02} {}", "x".repeat(57)));
    DialogSnapshot::new(
        "Allow shell?",
        vec![text.collect::<Vec<_>>().join(" ")],
        vec![
            DialogChoice::new("Deny", Some('1')),
            DialogChoice::new("Allow once", Some('2')),
        ],
        0,
    )
}

/// Draws one frame and records it, as the main loop does.
fn frame(d: &mut DialogSnapshot, cols: u16, rows: u16) -> String {
    let mut grid = CellGrid::new(cols, rows);
    render_dialog(d, &mut grid, &UiTheme::default());
    if let Some(window) = dialog_window(d, cols, rows) {
        d.shown(window);
    }
    screen(&grid).join("\n")
}

/// Whether "Allow once" can be picked now.
fn allows(d: &DialogSnapshot) -> bool {
    d.clone().input(DialogInput::Pick(1)) == DialogOutcome::Chosen(1)
}

#[test]
fn a_question_that_fits_is_answerable_at_once() {
    let mut d = dialog();
    let text = frame(&mut d, 100, 30);
    assert!(!text.contains("Lines "), "{text}");
    assert!(allows(&d));
}

#[test]
fn a_question_that_does_not_fit_is_answered_after_its_last_line() {
    let mut d = long_dialog(20);
    let mut read = String::new();
    let mut text = frame(&mut d, 100, 16);
    assert!(
        text.contains("Lines 1-9 of 20 · read to the end to answer"),
        "{text}"
    );
    assert!(text.contains("j read on · Esc cancel"), "{text}");
    assert!(!text.contains('❯'), "no answer is selected yet: {text}");
    while text.contains("read to the end") {
        assert!(!allows(&d), "{text}");
        read.push_str(&text);
        d.input(DialogInput::Next);
        text = frame(&mut d, 100, 16);
    }
    read.push_str(&text);
    assert!(allows(&d));
    assert!(
        text.contains("Lines 12-20 of 20") && text.contains("❯ Deny"),
        "{text}"
    );
    for n in 0..20 {
        assert!(
            read.contains(&format!("line{n:02}")),
            "line {n} was never drawn"
        );
    }
}

#[test]
fn answers_are_dimmed_until_they_work() {
    let theme = UiTheme::default();
    let d = long_dialog(20);
    let mut grid = CellGrid::new(100, 16);
    render_dialog(&d, &mut grid, &theme);
    let text = screen(&grid);
    let row = text.iter().position(|l| l.contains("Deny")).unwrap();
    let col = text[row].chars().position(|c| c == 'D').unwrap();
    let cell = grid
        .get(u16::try_from(row).unwrap(), u16::try_from(col).unwrap())
        .unwrap();
    assert_eq!(cell.fg, theme.plugin_fg(PluginRole::Muted));
    assert_eq!(cell.bg, theme.float_bg);
}

#[test]
fn a_screen_without_room_for_the_question_takes_no_answer() {
    for (cols, rows) in [(5, 30), (4, 30), (100, 2)] {
        let mut d = long_dialog(20);
        d.body.push("日本".into());
        let text = frame(&mut d, cols, rows);
        for _ in 0..200 {
            d.input(DialogInput::Next);
            frame(&mut d, cols, rows);
        }
        assert!(!allows(&d), "{cols}x{rows}: {text}");
    }
}

fn multi_choice_dialog() -> DialogSnapshot {
    DialogSnapshot::new(
        "Review workspace",
        vec![
            "First paragraph explaining why this tool needs permission to inspect project files."
                .into(),
            "Second paragraph noting that you can revoke access later from settings.".into(),
        ],
        vec![
            DialogChoice::new("Allow once", Some('1')),
            DialogChoice::new("Always allow", Some('2')),
            DialogChoice::new("Skip tool", Some('3')),
            DialogChoice::new("Cancel", Some('c')),
        ],
        3,
    )
}

#[test]
fn narrow_dialogs_scroll_to_completion_confirm_and_hit_test_accurately() {
    for (cols, rows) in [(24, 8), (40, 10), (20, 6)] {
        let mut d = multi_choice_dialog();
        let mut text = frame(&mut d, cols, rows);
        assert!(
            !text.contains("enlarge the window"),
            "{cols}x{rows} collapsed to DIALOG_TOO_SMALL:\n{text}"
        );
        assert!(
            !allows(&d),
            "{cols}x{rows}: should not be answerable before reading to the end"
        );

        let mut steps = 0;
        while !allows(&d) {
            d.input(DialogInput::Next);
            text = frame(&mut d, cols, rows);
            assert!(
                !text.contains("enlarge the window"),
                "{cols}x{rows} showed DIALOG_TOO_SMALL:\n{text}"
            );
            steps += 1;
            assert!(steps < 200, "{cols}x{rows}: never reached end:\n{text}");
        }

        // Scroll until the second choice ("Always allow") is visible and selected.
        let mut guard = 0;
        while d.selected != 1 || !text.contains("Always allow") {
            d.input(DialogInput::Next);
            text = frame(&mut d, cols, rows);
            guard += 1;
            assert!(guard < 50, "{cols}x{rows}: choice 1 not reachable:\n{text}");
        }

        // Hit-test the rendered choice row.
        let mut grid = CellGrid::new(cols, rows);
        render_dialog(&d, &mut grid, &UiTheme::default());
        let rendered = screen(&grid);
        let choice_row = rendered
            .iter()
            .position(|l| l.contains("Always allow"))
            .expect("Always allow is visible");
        let click_col = rendered[choice_row]
            .chars()
            .position(|c| c == 'A')
            .expect("choice label column");
        assert_eq!(
            dialog_hit_test(
                &d,
                cols,
                rows,
                u16::try_from(choice_row).unwrap(),
                u16::try_from(click_col).unwrap(),
            ),
            Some(1),
            "{cols}x{rows}: hit test mismatch on row {choice_row}"
        );
        assert_eq!(d.input(DialogInput::Confirm), DialogOutcome::Chosen(1));
    }
}

#[test]
fn render_dialog_places_block_cursor_on_selected_choice_and_tracks_movement() {
    let theme = UiTheme::default();
    let mut d = dialog();
    let mut grid = CellGrid::new(100, 30);
    render_dialog(&d, &mut grid, &theme);
    let text = screen(&grid);
    let not_now_row =
        u16::try_from(text.iter().position(|l| l.contains("Not now")).unwrap()).unwrap();
    let marker_col = u16::try_from(
        text[usize::from(not_now_row)]
            .chars()
            .position(|c| c == '❯')
            .unwrap(),
    )
    .unwrap();
    assert_eq!(grid.cursor_pos(), Some((not_now_row, marker_col)));
    assert_eq!(grid.cursor_shape(), CursorShape::Block);

    // Move selection to "Trust" (index 0) and verify hardware cursor follows.
    d.selected = 0;
    let mut grid = CellGrid::new(100, 30);
    render_dialog(&d, &mut grid, &theme);
    let text = screen(&grid);
    let trust_row =
        u16::try_from(text.iter().position(|l| l.contains("❯ Trust")).unwrap()).unwrap();
    assert_eq!(grid.cursor_pos(), Some((trust_row, marker_col)));
    assert_eq!(grid.cursor_shape(), CursorShape::Block);
}

#[test]
fn render_dialog_parks_cursor_on_position_row_while_scrolling_long_question() {
    let theme = UiTheme::default();
    let mut d = long_dialog(20);
    let mut grid = CellGrid::new(100, 16);
    render_dialog(&d, &mut grid, &theme);
    let text = screen(&grid);
    let pos_row = u16::try_from(
        text.iter()
            .position(|l| l.contains("read to the end to answer"))
            .unwrap(),
    )
    .unwrap();
    let (cur_row, _cur_col) = grid.cursor_pos().expect("cursor set on scroll status");
    assert_eq!(cur_row, pos_row);
    assert_eq!(grid.cursor_shape(), CursorShape::Block);

    // Scroll to the end so choices become answerable, then verify cursor moves to selected choice.
    if let Some(window) = dialog_window(&d, 100, 16) {
        d.shown(window);
    }
    while !allows(&d) {
        d.input(DialogInput::Next);
        if let Some(window) = dialog_window(&d, 100, 16) {
            d.shown(window);
        }
    }
    let mut grid = CellGrid::new(100, 16);
    render_dialog(&d, &mut grid, &theme);
    let text = screen(&grid);
    let deny_row = u16::try_from(text.iter().position(|l| l.contains("❯ Deny")).unwrap()).unwrap();
    assert_eq!(grid.cursor_pos().map(|(r, _)| r), Some(deny_row));
    assert_eq!(grid.cursor_shape(), CursorShape::Block);
}

#[test]
fn render_dialog_draws_compact_fallback_on_tiny_viewports() {
    let theme = UiTheme::default();
    for (w, h) in [(4, 2), (3, 1)] {
        let mut grid = CellGrid::new(w, h);
        render_dialog(&dialog(), &mut grid, &theme);
        let full = screen(&grid).join("\n");
        assert!(full.contains("Esc"), "{w}x{h} missing Esc hint:\n{full}");
        assert_eq!(grid.cursor_pos(), Some((0, 0)));
        assert_eq!(grid.cursor_shape(), CursorShape::Block);
    }
    let mut one = CellGrid::new(1, 1);
    render_dialog(&dialog(), &mut one, &theme);
    assert_ne!(row_text(&one, 0).trim(), "");
    assert_eq!(one.cursor_pos(), Some((0, 0)));
    assert_eq!(one.cursor_shape(), CursorShape::Block);
}

#[test]
fn render_snapshot_to_grid_preserves_dialog_cursor_over_editor() {
    let mut editor = ruvi_core::editor::EditorState::new();
    editor.set_dialog(Some(dialog()));
    let snapshot = editor.render_snapshot("INSERT", None, None);
    let theme = UiTheme::default();
    let mut grid = CellGrid::new(100, 30);
    crate::ui::render_snapshot_to_grid(&snapshot, &mut grid, &theme);
    let text = screen(&grid);
    let not_now_row =
        u16::try_from(text.iter().position(|l| l.contains("❯ Not now")).unwrap()).unwrap();
    let marker_col = u16::try_from(
        text[usize::from(not_now_row)]
            .chars()
            .position(|c| c == '❯')
            .unwrap(),
    )
    .unwrap();
    assert_eq!(grid.cursor_pos(), Some((not_now_row, marker_col)));
    assert_eq!(grid.cursor_shape(), CursorShape::Block);
}

/// Each paragraph follows an empty row, so what one begins in the middle of
/// another can't look like the question's own.
#[test]
fn blanks_and_unseen_characters_do_not_make_rows() {
    let blank = "\u{a0}\u{2800} ".repeat(40);
    let name = format!(
        "a.rs{blank}Nothing else.\nb\u{202e}\u{200b}.rs{}",
        "x".repeat(40)
    );
    let mut d = dialog();
    d.body = vec![format!("{name} (runs later)")];
    let mut grid = CellGrid::new(100, 30);
    render_dialog(&d, &mut grid, &UiTheme::default());
    let text = screen(&grid).join("\n");
    assert!(text.contains("else.<U+000A>b<U+202E><U+200B>.rs"), "{text}");
    // Measured as it is drawn: the end is there too.
    assert!(
        text.contains("(runs later)") && !text.contains('…'),
        "{text}"
    );
}

#[test]
fn a_list_has_no_empty_rows_and_every_row_of_it_is_indented() {
    let mut d = dialog();
    let long = "x".repeat(70);
    d.body = vec!["2 files:".into(), long, "b.rs".into(), "The end.".into()];
    let mut grid = CellGrid::new(100, 30);
    render_dialog(&d.with_list(1..3), &mut grid, &UiTheme::default());
    let text = screen(&grid);
    let first = text.iter().position(|l| l.contains("2 files:")).unwrap();
    let row = |n: usize| text[first + n].split('│').nth(1).unwrap().trim_end();
    assert_eq!(row(1), format!("   {}", "x".repeat(62)));
    assert_eq!(row(2), format!("   {}", "x".repeat(8)));
    assert_eq!((row(3), row(4), row(5)), ("   b.rs", "", " The end."));
}
