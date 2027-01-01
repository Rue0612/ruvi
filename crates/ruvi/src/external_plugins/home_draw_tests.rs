use ruvi_core::editor::EditorState;
use ruvi_core::layout::Rect;
use ruvi_protocols::plugin::{HomeContent, HomeItem, HomeItemKind, Span, Style, TabRef};
use ruvi_tui::ui::{BoxColors, CellGrid, Color, UiTheme};

use super::{HomeHit, HomeLayout, Shown, render, wrap};
use crate::external_plugins::home_tab::HomeTabs;

const AREA: Rect = Rect {
    row: 1,
    col: 0,
    width: 100,
    height: 24,
};

fn span(text: &str, style: Style) -> Span {
    Span {
        text: text.into(),
        style,
        bg: None,
    }
}

fn content(logo_rows: usize) -> HomeContent {
    let item = |key: &str, kind| HomeItem {
        key: key.into(),
        desc: format!("Item {key}"),
        kind,
        note: "7".into(),
        ..HomeItem::default()
    };
    HomeContent {
        logo: vec![vec![span("LOGO", Style::Brand)]; logo_rows],
        status: vec![span("Build", Style::Accent)],
        accent: Style::Accent,
        message: None,
        menu: vec![
            item("m", HomeItemKind::Action),
            item("p", HomeItemKind::Pending),
        ],
    }
}

fn homes(content: HomeContent) -> (EditorState, HomeTabs) {
    let mut editor = EditorState::new();
    let mut homes = HomeTabs::default();
    let tab = editor.new_tab();
    homes.open(&mut editor, tab, "demo", None);
    homes.update("demo", TabRef(tab.0), content).unwrap();
    (editor, homes)
}

fn draw(area: Rect, content: HomeContent) -> (HomeLayout, Vec<String>) {
    let (layout, grid) = draw_with(area, content, &UiTheme::default());
    let rows = (0..grid.height())
        .map(|row| {
            (0..grid.width())
                .filter_map(|col| {
                    grid.get(row, col)
                        .map(|c| grid.resolve_grapheme(&c.grapheme))
                })
                .collect()
        })
        .collect();
    (layout, rows)
}

fn draw_with(area: Rect, content: HomeContent, theme: &UiTheme) -> (HomeLayout, CellGrid) {
    let (editor, homes) = homes(content);
    let home = homes.here(&editor).unwrap();
    let layout = HomeLayout::new(area, home, None);
    let shown = Shown {
        home,
        input: None,
        hints: &[("j k".to_owned(), "move"), ("q".to_owned(), "close")],
        pending: 2,
    };
    let mut grid = CellGrid::new(100, 26);
    render(&layout, &shown, &mut grid, theme);
    (layout, grid)
}

fn row_of(rows: &[String], text: &str) -> Option<usize> {
    rows.iter().position(|r| r.contains(text))
}

#[test]
fn the_menu_shows_its_notes_and_the_count_of_what_waits() {
    let (_, rows) = draw(AREA, content(3));
    assert!(
        rows[row_of(&rows, "Item m").unwrap()]
            .trim_end()
            .ends_with('7')
    );
    let pending = &rows[row_of(&rows, "Item p").unwrap()];
    assert!(pending.trim_end().ends_with("2 waiting for you"));
    let keys = &rows[row_of(&rows, "j k move").unwrap()];
    assert!(keys.trim_end().ends_with("j k move   q close"));
    assert!(row_of(&rows, "Build").is_none());
}

#[test]
fn the_box_takes_the_menus_place_without_one() {
    let mut no_menu = content(3);
    no_menu.menu.clear();
    let (boxed, rows) = draw(AREA, no_menu);
    let (menu, _) = draw(AREA, content(3));
    assert_eq!(boxed.block.row, menu.block.row);
    assert_eq!(
        row_of(&rows, "Build"),
        Some(usize::from(boxed.block.row) + 3)
    );
    assert!(row_of(&rows, "Esc menu").is_some());
}

#[test]
fn a_logo_that_does_not_fit_goes_and_the_menu_stays() {
    let short = Rect { height: 9, ..AREA };
    let (layout, rows) = draw(short, content(6));
    assert_eq!(layout.logo, None);
    assert!(row_of(&rows, "LOGO").is_none());
    assert!(row_of(&rows, "Item m").is_some());
    let (tall, _) = draw(AREA, content(6));
    assert!(tall.logo.is_some());
}

#[test]
fn a_tiny_window_draws_nothing_outside_it() {
    for height in 0..6 {
        for width in [0, 1, 3, 10] {
            let area = Rect {
                height,
                width,
                ..AREA
            };
            let (_, rows) = draw(area, content(3));
            let below = usize::from(area.row + height);
            assert!(rows[below..].iter().all(|r| r.trim().is_empty()));
            for row in &rows {
                assert!(row.chars().skip(usize::from(width)).all(|c| c == ' '));
            }
        }
    }
}

#[test]
fn a_click_finds_the_menu_line() {
    let (layout, rows) = draw(AREA, content(3));
    let row = u16::try_from(row_of(&rows, "Item p").unwrap()).unwrap();
    let col = layout.block.col + 5;
    assert_eq!(layout.hit((col, row)), Some(HomeHit::Line(1)));
    assert_eq!(layout.hit((col, row + 1)), None);
    assert_eq!(layout.hit((0, row)), None);
}

#[test]
fn a_message_shows_under_the_block_and_wraps() {
    let mut failed = content(3);
    let text = "claude did not start: ".to_owned() + &"word ".repeat(12) + "END";
    failed.message = Some(span(&text, Style::Error));
    let (layout, rows) = draw(AREA, failed);
    let first = usize::from(layout.block.row + layout.block.height) + 1;
    assert_eq!(
        layout.block,
        draw(AREA, content(3)).0.block,
        "nothing moves"
    );
    assert_eq!(row_of(&rows, "claude did not start"), Some(first));
    assert_eq!(row_of(&rows, "END"), Some(first + 1));
    assert_eq!(row_of(&rows, "q close"), Some(first + 3));
}

#[test]
fn wrapping_breaks_at_spaces_and_inside_long_words() {
    assert_eq!(wrap("one two", 5), ["one ", "two"]);
    assert_eq!(wrap("abcdefgh", 3), ["abc", "def", "gh"]);
}

/// Why: the menu is a list too, and its chosen line looks like any other.
#[test]
fn the_chosen_line_takes_the_text_color_of_the_theme() {
    let (sand, night) = (Color::Rgb(174, 167, 152), Color::Rgb(21, 21, 21));
    let theme = UiTheme {
        dialog_selected_bg: sand,
        boxes: BoxColors {
            selected_fg: Some(night),
            ..BoxColors::UNSET
        },
        ..UiTheme::default()
    };
    let (_, grid) = draw_with(AREA, content(3), &theme);
    let line = |needle: &str| {
        let row = (0..grid.height()).find(|&row| grid.row_text(row).contains(needle));
        let cells = (0..grid.width()).filter_map(|col| grid.get(row?, col));
        let written = cells.filter(|cell| grid.resolve_grapheme(&cell.grapheme) != " ");
        written.map(|cell| (cell.fg, cell.bg)).collect::<Vec<_>>()
    };
    let (gap, texts) = (line("Item m")[0], line("Item m").split_off(1));
    assert_eq!(gap.1, sand);
    assert!(texts.len() > 5 && texts.iter().all(|&cell| cell == (night, sand)));
    assert!(line("Item p").iter().all(|cell| cell.1 != sand));
}

#[test]
fn selected_home_menu_row_carries_marked_and_reverses_only_under_no_color() {
    let full_theme = UiTheme {
        dialog_selected_bg: Color::Rgb(174, 167, 152),
        boxes: BoxColors {
            selected_fg: Some(Color::Rgb(21, 21, 21)),
            ..BoxColors::UNSET
        },
        ..UiTheme::default()
    };
    for theme in [UiTheme::default(), full_theme] {
        let (layout, grid) = draw_with(AREA, content(3), &theme);
        let sel_row = layout.block.row;
        let other_row = sel_row + 1;
        for col in layout.block.col..layout.block.col + layout.block.width {
            let cell = grid.get(sel_row, col).unwrap();
            assert!(
                cell.modifiers.contains(ruvi_tui::ui::CellModifiers::MARKED),
                "selected home menu cell at col {col} missing MARKED"
            );
        }
        assert!(
            !grid
                .get(other_row, layout.block.col + 2)
                .unwrap()
                .modifiers
                .contains(ruvi_tui::ui::CellModifiers::MARKED)
        );

        let mut no_color = ruvi_tui::tui::terminal::FrameSerializer::with_no_color(true);
        let nc_out = String::from_utf8(no_color.serialize(&grid).to_vec()).unwrap();
        assert!(nc_out.contains("\x1b[7m") || nc_out.contains(";7m"));

        let mut color = ruvi_tui::tui::terminal::FrameSerializer::with_no_color(false);
        let color_out = String::from_utf8(color.serialize(&grid).to_vec()).unwrap();
        assert!(!color_out.contains("\x1b[7m") && !color_out.contains(";7m"));
    }
}
