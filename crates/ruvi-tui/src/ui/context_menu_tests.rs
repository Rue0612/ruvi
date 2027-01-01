use ruvi_core::overlays::MenuGroup;

use super::*;
use crate::tui::FrameSerializer;
use crate::ui::block::BAR;

fn menu() -> ContextMenu {
    let group = |name, label| MenuGroup::new(name, vec![MenuItem::new(label, "a")]);
    ContextMenu::new(
        vec![group(None, "Open"), group(Some("File"), "New")],
        (0, 0),
    )
}

fn long_menu() -> ContextMenu {
    ContextMenu::new(
        vec![
            MenuGroup::new(
                Some("Edit"),
                vec![
                    MenuItem::new("Copy selection", "y"),
                    MenuItem::new("Cut selection", "d"),
                    MenuItem::new("Paste clipboard", "p"),
                ],
            ),
            MenuGroup::new(
                Some("LSP Actions"),
                vec![
                    MenuItem::new("Go to definition", "gd"),
                    MenuItem::new("Find references", "grr"),
                    MenuItem::new("Rename symbol", "grn"),
                ],
            ),
        ],
        (0, 0),
    )
}

#[test]
fn a_blank_row_goes_above_a_line_and_takes_no_click() {
    let area = context_menu_area(&menu(), 40, 20).unwrap();
    assert_eq!(area.height, 4);
    let at = |row| context_menu_item_at(&menu(), (40, 20), (area.top + row, area.left));
    assert_eq!([at(0), at(1), at(2), at(3)], [Some(0), None, None, Some(1)]);
}

#[test]
fn a_short_screen_drops_the_blank_rows_first_and_scrolls_below() {
    let area = context_menu_area(&menu(), 40, 3).unwrap();
    assert_eq!(area.height, 3);
    let second = context_menu_item_at(&menu(), (40, 3), (area.top + 2, area.left));
    assert_eq!(second, Some(1));

    let scrolled = context_menu_area(&menu(), 40, 2).unwrap();
    assert_eq!(scrolled.height, 2);
    assert!(context_menu_area(&menu(), 40, 0).is_none());
    assert!(context_menu_area(&menu(), 5, 10).is_none());
}

#[test]
fn selected_row_is_bold_and_marked_and_no_color_emits_reverse() {
    let theme = UiTheme::default();
    let mut grid = CellGrid::new(40, 12);
    let m = menu();
    let area = context_menu_area(&m, 40, 12).unwrap();
    draw_context_menu(&mut grid, &theme, &m);

    let sel_row = area.top;
    let unsel_row = area.top + 3;
    let marker_col = area.left + TEXT_AT;

    let key = grid.get(sel_row, marker_col).unwrap();
    assert_eq!(grid.resolve_grapheme(&key.grapheme), "a");
    assert!(key.modifiers.contains(CellModifiers::BOLD));
    assert!(key.modifiers.contains(CellModifiers::MARKED));
    assert_eq!(key.bg, theme.dialog_selected_bg);
    assert_eq!(
        grid.get(sel_row, area.left).unwrap().fg,
        theme.float_border_fg
    );

    let unselected = grid.get(unsel_row, marker_col).unwrap();
    assert_eq!(unselected.modifiers, CellModifiers::NONE);
    assert_eq!(unselected.bg, theme.block_bg());

    let bar_cell = grid.get(unsel_row, area.left).unwrap();
    assert_eq!(grid.resolve_grapheme(&bar_cell.grapheme), BAR);
    assert_eq!(bar_cell.fg, theme.gutter_fg);
    assert_eq!(bar_cell.bg, theme.block_bg());

    let header_cell = grid.get(area.top + 2, marker_col).unwrap();
    assert_eq!(header_cell.fg, theme.plugin_fg(PluginRole::Muted));
    assert_eq!(header_cell.bg, theme.block_bg());

    let mut ser = FrameSerializer::with_no_color(true);
    let output = String::from_utf8(ser.serialize(&grid).to_vec()).unwrap();
    assert!(output.contains("\x1b[1;7m") || output.contains("\x1b[7m"));
    assert!(!output.contains("38;2;"));
    assert!(!output.contains("48;2;"));
}

#[test]
fn narrow_viewport_clamps_width_and_truncates_with_ellipsis() {
    let theme = UiTheme::default();
    let mut grid = CellGrid::new(14, 12);
    let m = long_menu();
    let area = context_menu_area(&m, 14, 12).unwrap();
    assert_eq!(area.width, 14);
    draw_context_menu(&mut grid, &theme, &m);

    let row_text = grid.row_text(area.top + 2);
    assert!(
        row_text.contains(ELLIPSIS),
        "expected ellipsis in {row_text:?}"
    );
    let header_text = grid.row_text(area.top + 1);
    assert!(header_text.contains("Edit"));
}

#[test]
fn cjk_labels_truncate_without_splitting_wide_graphemes() {
    let theme = UiTheme::default();
    let m = ContextMenu::new(
        vec![MenuGroup::new(
            None,
            vec![MenuItem::new("日本語メニュー項目", "a")],
        )],
        (0, 0),
    );
    let mut grid = CellGrid::new(12, 5);
    let area = context_menu_area(&m, 12, 5).unwrap();
    assert_eq!(area.width, 12);
    draw_context_menu(&mut grid, &theme, &m);

    let text = grid.row_text(area.top);
    assert!(text.contains(ELLIPSIS), "expected ellipsis in {text:?}");
    let last_cell = grid.get(area.top, area.left + area.width - 1).unwrap();
    assert!(!last_cell.is_continuation);
}

#[test]
fn short_terminal_scrolls_selected_item_into_view_and_aligns_hit_test() {
    let theme = UiTheme::default();
    let mut m = long_menu();
    let screen = (30, 3);

    // At selection 0: scrolled near top, bottom overflow arrow visible.
    let mut grid = CellGrid::new(screen.0, screen.1);
    let area0 = context_menu_area(&m, screen.0, screen.1).unwrap();
    assert_eq!(area0.height, 3);
    draw_context_menu(&mut grid, &theme, &m);
    assert_eq!(
        grid.resolve_grapheme(
            &grid
                .get(area0.top + area0.height - 1, area0.left + area0.width - 1)
                .unwrap()
                .grapheme
        ),
        ARROW_DOWN
    );
    assert_eq!(
        grid.cursor_pos(),
        Some((area0.top + 1, area0.left + TEXT_AT))
    );
    assert_eq!(grid.cursor_shape(), CursorShape::Block);
    assert_eq!(
        context_menu_item_at(&m, screen, (area0.top + 1, area0.left + 2)),
        Some(0)
    );

    // Move selection to the last item (index 5): top overflow arrow visible.
    m.selected = 5;
    let mut grid_end = CellGrid::new(screen.0, screen.1);
    let area_end = context_menu_area(&m, screen.0, screen.1).unwrap();
    draw_context_menu(&mut grid_end, &theme, &m);
    assert_eq!(
        grid_end.resolve_grapheme(
            &grid_end
                .get(area_end.top, area_end.left + area_end.width - 1)
                .unwrap()
                .grapheme
        ),
        ARROW_UP
    );
    let selected_screen_row = area_end.top + area_end.height - 1;
    assert_eq!(
        grid_end.cursor_pos(),
        Some((selected_screen_row, area_end.left + TEXT_AT))
    );
    assert_eq!(
        context_menu_item_at(&m, screen, (selected_screen_row, area_end.left + 2)),
        Some(5)
    );
    assert_eq!(
        context_menu_item_at(&m, screen, (selected_screen_row - 1, area_end.left + 2)),
        Some(4)
    );
    assert_eq!(
        context_menu_item_at(&m, screen, (selected_screen_row - 2, area_end.left + 2)),
        Some(3)
    );
}

#[test]
fn a_menu_leaves_the_row_it_was_asked_for_on_in_sight_when_it_can() {
    let top = |row, rows| {
        let mut menu = menu();
        menu.at.0 = row;
        let area = context_menu_area(&menu, 40, rows).unwrap();
        (area.top, area.top + area.height)
    };
    assert_eq!(top(2, 20).0, 3, "under it");
    assert_eq!(top(18, 20).1, 18, "over it, without room under it");
    // No room on either side: it only stays on the screen.
    let (start, end) = top(3, 5);
    assert!(start < end && end <= 5);
}
