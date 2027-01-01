//! Every text in a box that Ruvi itself draws can be read in the built-in
//! themes (WCAG 2.2, AA). `ruvi-tui` tests the shared boxes.

use ruvi_tui::ui::{CellGrid, Color, UiTheme};

/// Least contrast of text and its background.
const TEXT_CONTRAST: f64 = 4.5;
/// Lines and bars say nothing that a text doesn't.
const DRAWING: [&str; 5] = ["", " ", "\u{258e}", "\u{2503}", "\u{2500}"];
const SIZE: (u16, u16) = (110, 30);

fn luminance(color: Color) -> f64 {
    let Color::Rgb(red, green, blue) = color else {
        panic!("not a color: {color:?}");
    };
    let part = |channel| {
        let share = f64::from(channel) / 255.0;
        if share <= 0.04045 {
            share / 12.92
        } else {
            ((share + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * part(red) + 0.7152 * part(green) + 0.0722 * part(blue)
}

fn contrast(a: Color, b: Color) -> f64 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// Draws a box in each theme that is made in code, and reads all of it.
pub(super) fn assert_reads(name: &str, draw: impl Fn(&mut CellGrid, &UiTheme)) {
    for (theme_name, theme) in [
        ("catppuccin-mocha", UiTheme::catppuccin_mocha_transparent()),
        ("high-contrast", UiTheme::high_contrast_transparent()),
    ] {
        let mut grid = CellGrid::new(SIZE.0, SIZE.1);
        draw(&mut grid, &theme);
        let mut texts = 0;
        let cells = (0..SIZE.1).flat_map(|row| (0..SIZE.0).map(move |col| (row, col)));
        for (row, col) in cells {
            let cell = grid.get(row, col).unwrap();
            let text = grid.resolve_grapheme(&cell.grapheme);
            if DRAWING.contains(&text) || cell.bg == Color::Reset {
                continue;
            }
            texts += 1;
            let found = contrast(cell.fg, cell.bg);
            assert!(
                found >= TEXT_CONTRAST,
                "{theme_name}: {text:?} of {name} has {found:.2}:1 in {:?}",
                grid.row_text(row).trim()
            );
        }
        assert!(texts > 0, "{theme_name}: {name} has no text");
    }
}
