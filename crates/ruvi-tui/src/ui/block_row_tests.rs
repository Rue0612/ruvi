use super::*;
use ruvi_core::overlays::{DialogChoice, DialogKind, DialogSnapshot};

use crate::ui::render::contrast::{LEAST_CONTRAST, contrast};
use crate::ui::{BoxColors, PluginRole};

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
        boxes: BoxColors {
            selected_fg: Some(NIGHT),
            ..BoxColors::UNSET
        },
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

/// Why: a text color that reads on the row was approved, and stays.
#[test]
fn without_a_text_color_a_row_keeps_the_colors_that_read() {
    for theme in [
        UiTheme::catppuccin_mocha_transparent(),
        UiTheme::high_contrast_transparent(),
    ] {
        assert_eq!(theme.boxes.selected_fg, None);
        let mut grid = box_in(&theme);
        let look = select_block_row(&mut grid, 0, AREA, &theme);
        let bar = grid.get(0, 1).unwrap();
        assert_eq!((bar.fg, bar.bg), (theme.float_border_fg, look.bg));
        assert_eq!(grid.row_text(0).trim(), BAR);
        let own = theme.float_fg;
        assert_eq!((look.fg(own), look.found_fg(own)), (own, own));
        assert_eq!(look.fg(Color::Reset), Color::Reset);
        let faint = Color::Rgb(108, 112, 134);
        assert_eq!(look.line_fg(faint), faint);
        for found in [look.fg(faint), look.found_fg(faint)] {
            assert!(contrast(found, look.bg).unwrap() >= LEAST_CONTRAST);
        }
        assert_eq!(look.weight(CellModifiers::NONE), CellModifiers::MARKED);
        assert!(
            !look
                .weight(CellModifiers::NONE)
                .contains(CellModifiers::BOLD)
        );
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

#[test]
fn a_theme_picks_the_color_of_found_letters_and_a_full_block_keeps_it_readable() {
    let (mut theme, _) = full_block();
    theme.boxes.match_fg = Some(NIGHT);
    let look = BlockRow::selected(&theme);
    assert_eq!(look.found_fg(SAND), NIGHT);
    theme.boxes.match_fg = Some(SAND);
    let found = BlockRow::selected(&theme).found_fg(SAND);
    assert!(contrast(found, SAND).unwrap() >= LEAST_CONTRAST);
}

/// Why: the bar says that the question needs care, on every row of it.
#[test]
fn a_full_block_leaves_the_bar_of_a_question_that_needs_care() {
    let (theme, _) = full_block();
    let bar_of_choice = |kind: DialogKind| {
        let choices = vec![DialogChoice::new("Quit", Some('q'))];
        let dialog = DialogSnapshot::new("Quit?", vec![], choices, 0).of_kind(kind);
        let mut grid = CellGrid::new(60, 20);
        crate::ui::render_dialog(&dialog, &mut grid, &theme);
        let mut at = (0..20).flat_map(|row| (1..60).map(move |col| (row, col)));
        // The first column of the block, and the bar's before it.
        let block = at.find(|&(row, col)| {
            let cell = |col| grid.get(row, col).unwrap();
            cell(col).bg == SAND && cell(col + 1).bg == SAND
        });
        let (row, first) = block.unwrap();
        let col = if kind == DialogKind::Plain {
            first
        } else {
            first - 1
        };
        let cell = grid.get(row, col).unwrap();
        let mark = grid.resolve_grapheme(&cell.grapheme).to_owned();
        (cell.fg, cell.bg, mark)
    };
    let warn = theme.plugin_fg(PluginRole::Warn);
    let kept = (warn, theme.block_bg(), BAR.to_owned());
    assert_eq!(bar_of_choice(DialogKind::Caution), kept);
    let gap = (theme.block_bg(), SAND, GAP.to_owned());
    assert_eq!(bar_of_choice(DialogKind::Plain), gap);
}

/// Every style a plugin can name reads on the ground of a card.
#[test]
fn a_card_reads_in_the_built_in_themes() {
    for theme in [
        UiTheme::catppuccin_mocha_transparent(),
        UiTheme::high_contrast_transparent(),
    ] {
        let mut grid = box_in(&theme);
        let look = card_block_row(&mut grid, 0, AREA, (false, true), &theme);
        assert_ne!(look.bg, theme.block_bg(), "the card has its own ground");
        let roles = [
            PluginRole::Muted,
            PluginRole::Accent,
            PluginRole::Key,
            PluginRole::Ok,
            PluginRole::Warn,
            PluginRole::Error,
            PluginRole::Info,
        ];
        for role in roles {
            let found = contrast(look.readable_fg(theme.plugin_fg(role)), look.bg).unwrap();
            assert!(found >= LEAST_CONTRAST, "{role:?}: {found}");
        }
    }
}

/// Why: beside a full block, only the bar can still say that the card waits.
#[test]
fn the_chosen_card_keeps_the_bar_of_what_waits() {
    let (theme, mut grid) = full_block();
    let bar = |grid: &CellGrid| {
        let cell = grid.get(0, AREA.col).unwrap();
        (cell.fg, cell.bg)
    };
    let look = card_block_row(&mut grid, 0, AREA, (true, true), &theme);
    assert_eq!(look.fg(theme.fg), NIGHT);
    let waiting = theme.plugin_fg(PluginRole::Warn);
    assert_eq!(bar(&grid), (waiting, theme.block_bg()));
    let mut grid = box_in(&theme);
    card_block_row(&mut grid, 0, AREA, (true, false), &theme);
    assert_eq!(bar(&grid), (theme.block_bg(), SAND), "a gap, no color");
}

#[test]
fn weight_marks_selected_rows_without_forcing_bold_when_selected_fg_is_none() {
    let plain = BlockRow::plain(NIGHT);
    assert_eq!(plain.weight(CellModifiers::NONE), CellModifiers::NONE);
    assert_eq!(plain.weight(CellModifiers::BOLD), CellModifiers::BOLD);

    let default_theme = UiTheme::default();
    assert_eq!(default_theme.boxes.selected_fg, None);
    let selected_none = BlockRow::selected(&default_theme);
    assert_eq!(
        selected_none.weight(CellModifiers::NONE),
        CellModifiers::MARKED
    );
    assert_eq!(
        selected_none.weight(CellModifiers::BOLD),
        CellModifiers::BOLD | CellModifiers::MARKED
    );

    let (full_theme, _) = full_block();
    let selected_full = BlockRow::selected(&full_theme);
    assert_eq!(
        selected_full.weight(CellModifiers::NONE),
        CellModifiers::BOLD | CellModifiers::MARKED
    );
}

#[test]
fn card_block_row_marks_chosen_bar_and_renders_waiting_cue() {
    let theme = UiTheme::default();
    let mut waiting_unselected = box_in(&theme);
    card_block_row(&mut waiting_unselected, 0, AREA, (false, true), &theme);
    let bar = waiting_unselected.get(0, AREA.col).unwrap();
    let cue = waiting_unselected.get(0, AREA.col + 1).unwrap();
    assert_eq!(waiting_unselected.resolve_grapheme(&bar.grapheme), BAR);
    assert!(!bar.modifiers.contains(CellModifiers::MARKED));
    assert_eq!(
        waiting_unselected.resolve_grapheme(&cue.grapheme),
        WAIT_MARK
    );
    assert!(!cue.modifiers.contains(CellModifiers::MARKED));

    let mut waiting_chosen = box_in(&theme);
    card_block_row(&mut waiting_chosen, 0, AREA, (true, true), &theme);
    let bar = waiting_chosen.get(0, AREA.col).unwrap();
    let cue = waiting_chosen.get(0, AREA.col + 1).unwrap();
    assert_eq!(waiting_chosen.resolve_grapheme(&bar.grapheme), BAR);
    assert!(bar.modifiers.contains(CellModifiers::MARKED));
    assert_eq!(waiting_chosen.resolve_grapheme(&cue.grapheme), WAIT_MARK);
    assert!(cue.modifiers.contains(CellModifiers::MARKED));

    let mut chosen_plain = box_in(&theme);
    card_block_row(&mut chosen_plain, 0, AREA, (true, false), &theme);
    let bar = chosen_plain.get(0, AREA.col).unwrap();
    let pad = chosen_plain.get(0, AREA.col + 1).unwrap();
    assert!(bar.modifiers.contains(CellModifiers::MARKED));
    assert_eq!(chosen_plain.resolve_grapheme(&pad.grapheme), " ");
    assert!(pad.modifiers.contains(CellModifiers::MARKED));
}
