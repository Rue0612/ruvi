use super::*;
use crate::ui::render::contrast::{LEAST_CONTRAST, contrast};

const AREA: Rect = Rect {
    row: 0,
    col: 1,
    width: 12,
    height: 1,
};
const SAND: Color = Color::Rgb(174, 167, 152);
const NIGHT: Color = Color::Rgb(21, 21, 21);

/// A theme whose selected row is a full block, and a grid with the box's
/// background, as [`crate::ui::draw_block`] leaves it.
fn full_block() -> (UiTheme, CellGrid) {
    let theme = UiTheme {
        dialog_selected_bg: SAND,
        dialog_selected_fg: Some(NIGHT),
        ..UiTheme::default()
    };
    let grid = box_in(&theme);
    (theme, grid)
}

fn box_in(theme: &UiTheme) -> CellGrid {
    let mut grid = CellGrid::new(14, 1);
    for col in 0..14 {
        let (fg, bg) = (theme.float_fg, theme.block_bg());
        grid.set_cell_with_char(0, col, ' ', fg, bg, None, CellModifiers::NONE);
    }
    grid
}

/// Why: the look of the built-in themes was approved, and stays.
#[test]
fn without_a_text_color_a_row_keeps_the_colors_of_its_texts() {
    for theme in [
        UiTheme::catppuccin_mocha_transparent(),
        UiTheme::high_contrast_transparent(),
    ] {
        assert_eq!(theme.dialog_selected_fg, None);
        let mut grid = box_in(&theme);
        let look = select_block_row(&mut grid, 0, AREA, &theme);
        let bar = grid.get(0, 1).unwrap();
        assert_eq!((bar.fg, bar.bg), (theme.float_border_fg, look.bg));
        assert_eq!(grid.row_text(0).trim(), BAR);
        let own = Color::Rgb(1, 2, 3);
        assert_eq!((look.fg(own), look.found_fg(own)), (own, own));
        assert_eq!(look.weight(CellModifiers::NONE), CellModifiers::NONE);
        assert!(look.is_selected());
    }
}

#[test]
fn a_text_color_makes_the_row_a_full_block_with_a_stripe_and_a_gap() {
    let (theme, mut grid) = full_block();
    let look = select_block_row(&mut grid, 0, AREA, &theme);
    let gap = grid.get(0, 1).unwrap();
    assert_eq!((gap.fg, gap.bg), (theme.block_bg(), SAND));
    assert_eq!(grid.row_text(0).trim(), GAP);
    assert_eq!(grid.get(0, 0).unwrap().bg, theme.block_bg());

    let green = Color::Rgb(0, 216, 120);
    let spans = [("A".to_owned(), green, CellModifiers::MARKED)];
    look.put(&mut grid, (0, 3), &spans, 8);
    let mark = grid.get(0, 3).unwrap();
    assert_eq!((mark.fg, mark.bg), (NIGHT, SAND));
    let bold = CellModifiers::BOLD | CellModifiers::MARKED;
    assert_eq!(mark.modifiers, bold);
}

#[test]
fn found_letters_keep_their_hue_and_can_be_read_on_a_full_block() {
    let (mut theme, _) = full_block();
    theme.statusline_mode_bg = Color::Rgb(226, 133, 254);
    let look = BlockRow::selected(&theme);
    let found = look.found_fg(theme.statusline_mode_bg);
    assert_eq!(found, Color::Rgb(79, 46, 88));
    assert!(contrast(found, look.bg).unwrap() >= LEAST_CONTRAST);
}

/// Why: a gap in the terminal's own background would be drawn in its text's.
#[test]
fn a_row_over_the_terminals_own_background_has_no_gap() {
    let (theme, _) = full_block();
    let mut grid = CellGrid::new(14, 1);
    assert_eq!(grid.get(0, 1).unwrap().bg, Color::Reset);
    select_block_row(&mut grid, 0, AREA, &theme);
    assert_eq!(grid.row_text(0).trim(), "");
}
