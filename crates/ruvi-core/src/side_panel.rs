//! The panel at the left of the windows, such as the file tree's sidebar.
//!
//! The layout only keeps the columns. Whoever asked for them draws in them,
//! and the last column is where the panel is dragged wider or narrower.

use crate::layout::Rect;

/// Narrowest screen, in columns, with a panel beside the windows.
pub const MIN_SCREEN_COLS: u16 = 60;
/// Narrowest panel.
pub const MIN_WIDTH: u16 = 16;

/// The widest panel on a screen of `cols`: the windows keep half of it.
#[must_use]
pub const fn max_width(cols: u16) -> u16 {
    cols / 2
}

/// Splits `content`, the screen between the tabline and the command line,
/// into what the windows keep and a panel of about `wanted` columns. A screen
/// that is too narrow has no panel.
#[must_use]
pub fn split(content: Rect, wanted: u16) -> (Rect, Option<Rect>) {
    if content.width < MIN_SCREEN_COLS || content.height < 2 {
        return (content, None);
    }
    let width = wanted.clamp(MIN_WIDTH, max_width(content.width));
    let panel = Rect { width, ..content };
    let windows = Rect {
        col: content.col + width,
        width: content.width - width,
        ..content
    };
    (windows, Some(panel))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Rect = Rect {
        row: 1,
        col: 0,
        width: 100,
        height: 26,
    };

    #[test]
    fn the_panel_takes_the_left_columns() {
        let (windows, panel) = split(SCREEN, 30);
        let panel = panel.unwrap();
        assert_eq!((panel.col, panel.width, panel.height), (0, 30, 26));
        assert_eq!((windows.col, windows.width), (30, 70));
    }

    #[test]
    fn the_width_stays_within_its_limits() {
        assert_eq!(split(SCREEN, 3).1.unwrap().width, MIN_WIDTH);
        assert_eq!(split(SCREEN, 90).1.unwrap().width, 50);
    }

    #[test]
    fn a_narrow_screen_has_no_panel() {
        let narrow = Rect {
            width: MIN_SCREEN_COLS - 1,
            ..SCREEN
        };
        assert_eq!(split(narrow, 30), (narrow, None));
    }
}
