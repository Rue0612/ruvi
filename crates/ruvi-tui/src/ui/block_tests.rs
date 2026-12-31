use super::*;
use crate::ui::render::contrast::contrast;

const AREA: Rect = Rect {
    row: 1,
    col: 2,
    width: 34,
    height: 8,
};
const KEYS: &[KeyHint] = &[("Enter", "open"), ("Esc", "close")];

fn grid() -> CellGrid {
    CellGrid::new(40, 10)
}

#[test]
fn an_airy_block_leaves_the_rows_between_title_and_keys() {
    let theme = UiTheme::default();
    let block = Block {
        title: "Problems",
        beside: "2 errors",
        keys: KEYS,
        airy: true,
        ..Block::default()
    };
    let mut grid = grid();
    let content = draw_block(&mut grid, AREA, &block, &theme);
    assert_eq!(content, block.content(AREA));
    assert_eq!((content.row, content.col), (4, 4));
    assert_eq!((content.width, content.height), (30, 2));
    assert_eq!(block.size(30, 2), (AREA.width, AREA.height));
    assert_eq!(block.size(3, 2).0, 26);
    let title = format!("  {BAR} Problems{}2 errors", " ".repeat(14));
    assert_eq!(grid.row_text(2).trim_end(), title);
    assert_eq!(
        grid.row_text(7).trim(),
        format!("{BAR} Enter open   Esc close")
    );
    assert_eq!(grid.row_text(8).trim(), BAR);
    assert_eq!(grid.row_text(9).trim(), "");
    assert_eq!(grid.get(2, 2).unwrap().fg, theme.block_bar_fg());
}

#[test]
fn a_bare_block_is_all_content_and_its_bar_has_the_color_of_its_role() {
    let theme = UiTheme::default();
    let block = Block {
        role: Some(PluginRole::Error),
        ..Block::default()
    };
    let mut grid = grid();
    let content = draw_block(&mut grid, AREA, &block, &theme);
    assert_eq!((content.row, content.height), (AREA.row, AREA.height));
    assert_eq!(block.extra_rows(), 0);
    let bar = grid.get(1, 2).unwrap().fg;
    assert_eq!(bar, theme.plugin_fg(PluginRole::Error));
}

#[test]
fn a_long_title_is_cut_and_the_text_beside_it_is_not() {
    let block = Block {
        title: "A title much longer than its block is wide",
        beside: "Plugin demo",
        ..Block::default()
    };
    let mut grid = grid();
    draw_block(&mut grid, AREA, &block, &UiTheme::default());
    let row = grid.row_text(1);
    assert!(row.contains("\u{2026}  Plugin demo"), "{row}");
}

#[test]
fn a_block_without_room_draws_nothing_outside_its_area() {
    let block = Block {
        title: "Title",
        keys: KEYS,
        airy: true,
        ..Block::default()
    };
    for (width, height) in [(1, 1), (3, 2), (5, 3), (10, 4)] {
        let area = Rect {
            width,
            height,
            ..AREA
        };
        let mut grid = grid();
        let content = draw_block(&mut grid, area, &block, &UiTheme::default());
        assert_eq!(content.height, 0);
        for row in 0..10 {
            for col in 0..40 {
                let inside = (1..1 + height).contains(&row) && (2..2 + width).contains(&col);
                let blank = grid.get(row, col).unwrap() == CellGrid::new(1, 1).get(0, 0).unwrap();
                assert!(inside || blank, "{width}x{height}: {row},{col}");
            }
        }
    }
}

#[test]
fn a_theme_can_name_the_color_of_every_box() {
    let mut theme = UiTheme::default();
    let mixed = theme.block_bg();
    assert_ne!(mixed, theme.float_bg);
    let white = Color::Rgb(255, 255, 255);
    theme.boxes.bg = Some(white);
    assert_eq!(theme.block_bg(), white);
    // The chat has keys of its own.
    assert_eq!(theme.chat_selected_bg(), mixed);
}

/// Why: a terminal makes faint text darker, which on a light background is
/// stronger and not fainter.
#[test]
fn what_is_behind_a_box_fades_toward_its_background() {
    let (ink, paper) = (Color::Rgb(20, 20, 20), Color::Rgb(220, 226, 232));
    let theme = UiTheme::default();
    let dimmed = |fg: Color, bg: Color, theme: &UiTheme| {
        let mut grid = CellGrid::new(1, 1);
        grid.set_cell(0, 0, "x", fg, bg, Some(fg), CellModifiers::BOLD);
        grid.dim(theme);
        let cell = grid.get(0, 0).unwrap();
        (cell.fg, cell.bg, cell.underline_color, cell.modifiers)
    };
    for (fg, bg) in [(ink, paper), (paper, ink)] {
        let faded = mix(fg, bg, FADE_PERMILLE);
        let (now, behind) = (contrast(faded, bg).unwrap(), contrast(fg, bg).unwrap());
        assert!(now < behind);
        let expected = (faded, bg, Some(faded), CellModifiers::NONE);
        assert_eq!(dimmed(fg, bg, &theme), expected);
    }
    // Only the terminal knows its own colors, so there it makes the text faint.
    let own = Color::Reset;
    for (fg, bg) in [(ink, own), (own, paper), (Color::Indexed(1), paper)] {
        let expected = (fg, bg, Some(fg), CellModifiers::DIM);
        assert_eq!(dimmed(fg, bg, &theme), expected);
    }
    let gray = UiTheme {
        no_color: true,
        ..UiTheme::default()
    };
    assert_eq!(dimmed(ink, paper, &gray).3, CellModifiers::DIM);
}
