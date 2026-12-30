use super::render_tests::{languages, screen};
use super::*;
use ruvi_modal::{KeyCode, KeyModifiers};
use ruvi_tui::ui::{CursorShape, MouseButton, MouseKind};

fn press_key(rig: &mut tests::Rig, code: KeyCode, modifiers: KeyModifiers) {
    rig.screen.handle_key_inner(KeyPress::new(code, modifiers));
}

#[test]
fn clipped_details_scroll_with_ctrl_d_u_and_page_keys_and_reset_on_row_change() {
    let mut rig = languages();
    // 70x18 uses stacked mode: room = 18 - (5 + 2) = 11 > 10, so details gets 6 rows (3 content rows).
    let (_, initial) = screen(&rig, 70, 18);
    assert!(initial.contains("1–3 of "), "{initial}");
    assert!(initial.contains("C and C++"), "{initial}");
    assert!(!initial.contains("crates.io: clangd"), "{initial}");

    // Ctrl-d scrolls details down and updates the range cue.
    press_key(&mut rig, KeyCode::Char('d'), KeyModifiers::CTRL);
    let (_, after_ctrl_d) = screen(&rig, 70, 18);
    assert!(rig.screen.details_scroll.get() > 0, "{after_ctrl_d}");
    assert!(!after_ctrl_d.contains("1–3 of "), "{after_ctrl_d}");

    // Ctrl-u scrolls back to the top.
    press_key(&mut rig, KeyCode::Char('u'), KeyModifiers::CTRL);
    let (_, after_ctrl_u) = screen(&rig, 70, 18);
    assert_eq!(rig.screen.details_scroll.get(), 0);
    assert!(after_ctrl_u.contains("1–3 of "), "{after_ctrl_u}");

    // PageDown advances by a full page until bottom fields become visible.
    press_key(&mut rig, KeyCode::PageDown, KeyModifiers::NONE);
    let (_, page1) = screen(&rig, 70, 18);
    assert!(page1.contains("4–6 of "), "{page1}");
    press_key(&mut rig, KeyCode::PageDown, KeyModifiers::NONE);
    press_key(&mut rig, KeyCode::PageDown, KeyModifiers::NONE);
    let (_, bottom) = screen(&rig, 70, 18);
    assert!(bottom.contains("crates.io: clangd"), "{bottom}");

    // PageUp scrolls back up.
    let at_bottom = rig.screen.details_scroll.get();
    press_key(&mut rig, KeyCode::PageUp, KeyModifiers::NONE);
    let _ = screen(&rig, 70, 18);
    assert!(rig.screen.details_scroll.get() < at_bottom);

    // Moving to another row resets details_scroll to 0.
    assert!(rig.screen.details_scroll.get() > 0);
    rig.press('j');
    assert_eq!(rig.screen.selected(), 1);
    assert_eq!(rig.screen.details_scroll.get(), 0);
    let (_, second_row) = screen(&rig, 70, 18);
    assert!(second_row.contains("1–3 of "), "{second_row}");

    // Jumping with `g` resets details_scroll to 0.
    press_key(&mut rig, KeyCode::PageDown, KeyModifiers::NONE);
    let _ = screen(&rig, 70, 18);
    assert!(rig.screen.details_scroll.get() > 0);
    rig.press('g');
    assert_eq!(rig.screen.selected(), 0);
    assert_eq!(rig.screen.details_scroll.get(), 0);

    // Mouse click on another row resets details_scroll to 0.
    press_key(&mut rig, KeyCode::PageDown, KeyModifiers::NONE);
    let (_, text) = screen(&rig, 70, 18);
    assert!(rig.screen.details_scroll.get() > 0);
    let row = text
        .lines()
        .position(|l| l.contains("✓ rust_analyzer"))
        .unwrap();
    let col = text
        .lines()
        .nth(row)
        .unwrap()
        .chars()
        .position(|c| c == 'R')
        .unwrap();
    assert!(rig.screen.mouse(MouseEvent {
        kind: MouseKind::Down(MouseButton::Left),
        row: u16::try_from(row).unwrap(),
        column: u16::try_from(col).unwrap(),
        modifiers: ruvi_tui::ui::KeyModifiers::default(),
    }));
    assert_eq!(rig.screen.selected(), 1);
    assert_eq!(rig.screen.details_scroll.get(), 0);

    // Tab toggle resets details_scroll to 0.
    press_key(&mut rig, KeyCode::PageDown, KeyModifiers::NONE);
    let _ = screen(&rig, 70, 18);
    assert!(rig.screen.details_scroll.get() > 0);
    press_key(&mut rig, KeyCode::Tab, KeyModifiers::NONE);
    assert_eq!(rig.screen.details_scroll.get(), 0);
}

#[test]
fn small_viewports_open_to_list_and_tab_toggles_full_pane_details() {
    for (cols, rows) in [(80, 14), (60, 12)] {
        let mut rig = languages();

        // Opening on a small viewport shows the list first with `Tab show details`.
        let (_, list_view) = screen(&rig, cols, rows);
        assert!(
            list_view.contains("C and C++") && list_view.contains("Rust"),
            "{cols}x{rows}:\n{list_view}"
        );
        assert!(
            list_view.contains("Tab show details"),
            "{cols}x{rows}:\n{list_view}"
        );
        assert!(
            !list_view.contains("Errors, completion"),
            "{cols}x{rows}:\n{list_view}"
        );

        // Pressing Tab enters full-pane details with `Tab back to list` and cursor at top-left.
        press_key(&mut rig, KeyCode::Tab, KeyModifiers::NONE);
        let (grid, full_view) = screen(&rig, cols, rows);
        assert!(
            full_view.contains("Tab back to list"),
            "{cols}x{rows}:\n{full_view}"
        );
        assert!(
            !full_view.contains("✓ rust_analyzer"),
            "{cols}x{rows}:\n{full_view}"
        );
        assert!(
            full_view.contains("C and C++"),
            "{cols}x{rows}:\n{full_view}"
        );
        assert!(
            full_view.contains("X remove"),
            "{cols}x{rows}:\n{full_view}"
        );
        assert_eq!(grid.cursor_shape(), CursorShape::Block);
        let (crow, ccol) = grid.cursor_pos().unwrap();
        assert_eq!(
            grid.get(crow, ccol).map(|c| c.bg),
            Some(UiTheme::default().float_bg),
            "{cols}x{rows}: cursor should be on details panel"
        );

        // j/k/G/g scroll full-pane details without moving the hidden list selection.
        assert_eq!(rig.screen.selected(), 0);
        rig.press('j');
        let (_, after_j) = screen(&rig, cols, rows);
        assert_eq!(rig.screen.selected(), 0);
        assert!(
            rig.screen.details_scroll.get() > 0,
            "{cols}x{rows}:\n{after_j}"
        );

        rig.press('G');
        let (_, at_bottom) = screen(&rig, cols, rows);
        assert_eq!(rig.screen.selected(), 0);
        assert!(
            at_bottom.contains("crates.io: clangd"),
            "{cols}x{rows}:\n{at_bottom}"
        );

        rig.press('g');
        let _ = screen(&rig, cols, rows);
        assert_eq!(rig.screen.details_scroll.get(), 0);

        // Mouse wheel scrolls details; left click is ignored while list is hidden.
        assert!(rig.screen.mouse(MouseEvent {
            kind: MouseKind::ScrollDown,
            row: 5,
            column: 10,
            modifiers: ruvi_tui::ui::KeyModifiers::default(),
        }));
        let _ = screen(&rig, cols, rows);
        assert!(rig.screen.details_scroll.get() > 0);
        assert_eq!(rig.screen.selected(), 0);
        assert!(!rig.screen.mouse(MouseEvent {
            kind: MouseKind::Down(MouseButton::Left),
            row: 5,
            column: 10,
            modifiers: ruvi_tui::ui::KeyModifiers::default(),
        }));

        // Esc returns to the list without closing `:packages`.
        press_key(&mut rig, KeyCode::Esc, KeyModifiers::NONE);
        assert!(rig.screen.is_open());
        let (_, back_via_esc) = screen(&rig, cols, rows);
        assert!(
            back_via_esc.contains("Tab show details") && back_via_esc.contains("✓ rust_analyzer"),
            "{cols}x{rows}:\n{back_via_esc}"
        );

        // Tab opens full-pane details again, and Tab returns to the list.
        press_key(&mut rig, KeyCode::Tab, KeyModifiers::NONE);
        let (_, full_again) = screen(&rig, cols, rows);
        assert!(full_again.contains("Tab back to list"));
        press_key(&mut rig, KeyCode::Tab, KeyModifiers::NONE);
        let (_, back_via_tab) = screen(&rig, cols, rows);
        assert!(back_via_tab.contains("Tab show details"));
    }
}

#[test]
fn resizing_to_wide_or_tall_viewport_clears_full_pane_mode() {
    for (wide_cols, wide_rows) in [(110, 30), (70, 30)] {
        let mut rig = languages();
        let _ = screen(&rig, 80, 14);
        press_key(&mut rig, KeyCode::Tab, KeyModifiers::NONE);
        let (_, full) = screen(&rig, 80, 14);
        assert!(full.contains("Tab back to list"), "{full}");

        // Resizing to a viewport that can split exits full-pane mode automatically.
        let (_, resized) = screen(&rig, wide_cols, wide_rows);
        assert!(
            resized.contains("✓ rust_analyzer") && resized.contains("Errors, completion"),
            "{wide_cols}x{wide_rows}:\n{resized}"
        );
        assert!(
            resized.contains("Tab hide details"),
            "{wide_cols}x{wide_rows}:\n{resized}"
        );
        assert!(!rig.screen.details_full.get());

        // `j` moves the list selection again instead of scrolling details.
        rig.press('j');
        assert_eq!(rig.screen.selected(), 1);
    }
}

#[test]
fn filtering_to_empty_while_in_full_pane_exits_to_empty_state() {
    let mut rig = languages();
    let _ = screen(&rig, 80, 14);
    press_key(&mut rig, KeyCode::Tab, KeyModifiers::NONE);
    let (_, full) = screen(&rig, 80, 14);
    assert!(full.contains("Tab back to list"), "{full}");

    // Filter to a query with zero matches.
    rig.press('/');
    for ch in "zzzzzz".chars() {
        rig.press(ch);
    }
    press_key(&mut rig, KeyCode::Enter, KeyModifiers::NONE);
    let (_, empty) = screen(&rig, 80, 14);
    assert!(!rig.screen.details_full.get());
    assert!(empty.contains("No matching packages."), "{empty}");
}

#[test]
fn narrow_32_col_details_panel_keeps_range_cue_inside_bounds() {
    let rig = languages();
    // 84 cols with 46-col list leaves 32-col side details; height 10 forces clipping.
    let (_, text) = screen(&rig, 84, 10);
    assert!(text.contains("of "), "{text}");
    // Verify no line overflows the 84-column grid and the cue does not overwrite the border.
    for line in text.lines() {
        assert!(line.chars().count() <= 84, "{line}");
    }
    // Check keys remain intact on their row.
    assert!(text.contains("X remove"), "{text}");
}
