//! What the debugger's screen shows (`:help debug`): the panel on the left,
//! the program's output at the bottom, and where the program stopped.
//!
//! The host fills a [`DebugView`]; the layout keeps room for it, and a
//! frontend draws it.

use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::layout::Rect;

/// Narrowest screen, in columns, that shows the panel next to the code.
const PANEL_MIN_COLS: u16 = 60;
/// Most columns of the panel, its divider included.
const PANEL_MAX_WIDTH: u16 = 44;
/// The panel takes one column of this many.
const PANEL_SHARE: u16 = 3;
/// Fewest rows, over the command line, with room for the output.
const OUTPUT_MIN_ROWS: u16 = 8;
/// Fewest rows of the output itself, its title included.
const OUTPUT_MIN_HEIGHT: u16 = 3;
/// The output takes one row of this many.
const OUTPUT_SHARE: u16 = 3;
/// Most rows of the output, its title included.
pub const OUTPUT_MAX_ROWS: u16 = 14;

/// How a piece of the panel is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DebugInk {
    /// The name of a part of the panel.
    Heading,
    /// A group of variables.
    Group,
    /// Text.
    Plain,
    /// Text of less weight.
    Faint,
    /// The value of a variable.
    Value,
    /// The value of a variable that changed since the last stop.
    Changed,
    /// A breakpoint's sign.
    Breakpoint(crate::breakpoints::BreakpointKind),
}

/// One line of the panel.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DebugLine {
    /// Its pieces, from the left.
    pub pieces: Vec<(DebugInk, String)>,
    /// Shown at the right edge, in faint text.
    pub right: String,
    /// Whether it is the call whose variables show.
    pub current: bool,
}

/// Where a line of the output came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputKind {
    /// The program.
    Program,
    /// The program's errors.
    Error,
    /// A breakpoint that prints a message, or the debugger.
    Debugger,
    /// Cargo.
    Build,
}

/// One line of the output.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutputLine {
    /// Where it came from.
    pub kind: OutputKind,
    /// The text, without its line break.
    pub text: String,
}

/// The line where the program stopped, and the values next to the code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DebugStop {
    /// The file.
    pub path: PathBuf,
    /// 0-based row.
    pub row: usize,
    /// Pieces of text to show after the end of a row.
    pub values: BTreeMap<usize, Vec<(DebugInk, String)>>,
    /// Why the program can't go on from there, shown under the row.
    pub problem: Option<String>,
}

/// Focus, wrapping, and scroll state of the output pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OutputView {
    /// Whether the output pane has keyboard focus.
    pub focused: bool,
    /// Whether long lines soft-wrap to the pane width (`true` by default).
    pub wrap: bool,
    /// Horizontal scroll offset in display columns (used when `wrap` is `false`).
    pub horizontal_offset: usize,
    /// Total number of buffered output lines.
    pub total_lines: usize,
    /// Number of buffered lines hidden above the current slice.
    pub hidden_above: usize,
    /// Number of buffered lines hidden below the current slice.
    pub hidden_below: usize,
}

impl Default for OutputView {
    fn default() -> Self {
        Self {
            focused: false,
            wrap: true,
            horizontal_offset: 0,
            total_lines: 0,
            hidden_above: 0,
            hidden_below: 0,
        }
    }
}

/// Everything the debugger shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DebugView {
    /// The lines of the panel; `None` hides it with the output.
    pub panel: Option<Vec<DebugLine>>,
    /// First line of the panel on the screen.
    pub panel_top: usize,
    /// The selected line, while the panel has the keys.
    pub selected: Option<usize>,
    /// The lines of the output to show, oldest first. The last ones win when
    /// they don't all fit; [`OUTPUT_MAX_ROWS`] are always enough.
    pub output: Vec<OutputLine>,
    /// Focus, wrapping, and scroll state of the output pane.
    pub output_view: OutputView,
    /// Where the program stopped; `None` while it runs.
    pub stop: Option<DebugStop>,
    /// What the debugger is doing, for the statusline.
    pub status: String,
    /// Keys to show while the command line is free.
    pub hints: String,
}

/// Where the parts of a [`DebugView`] go.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DebugAreas {
    /// The panel, its divider in the last column.
    pub panel: Option<Rect>,
    /// The output, its title in the first row.
    pub output: Option<Rect>,
    /// The statusline of a window that is alone on the screen: under the
    /// output and as wide as the screen. The output's title takes its place
    /// in the window.
    pub statusline: Option<Rect>,
}

impl DebugView {
    /// Splits `content`, the screen between the tabline and the command line,
    /// into what the windows keep and the debugger's areas. `alone` says that
    /// only one window shows.
    #[must_use]
    pub fn split(&self, content: Rect, alone: bool) -> (Rect, DebugAreas) {
        let mut windows = content;
        let mut areas = DebugAreas::default();
        if self.panel.is_none() {
            return (windows, areas);
        }
        let mut panel_height = content.height;
        let output_height = (content.height >= OUTPUT_MIN_ROWS)
            .then(|| (content.height / OUTPUT_SHARE).clamp(OUTPUT_MIN_HEIGHT, OUTPUT_MAX_ROWS));
        if alone && output_height.is_some() {
            panel_height -= 1;
            areas.statusline = Some(Rect {
                row: content.row + panel_height,
                height: 1,
                ..content
            });
        }
        if content.width >= PANEL_MIN_COLS {
            let width = (content.width / PANEL_SHARE + 1).min(PANEL_MAX_WIDTH);
            areas.panel = Some(Rect {
                width,
                height: panel_height,
                ..content
            });
            windows.col += width;
            windows.width -= width;
        }
        if let Some(height) = output_height {
            let row = content.row + panel_height - height;
            areas.output = Some(Rect {
                row,
                height,
                ..windows
            });
            windows.height = row - content.row + u16::from(alone);
        }
        (windows, areas)
    }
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

    fn open() -> DebugView {
        DebugView {
            panel: Some(Vec::new()),
            ..DebugView::default()
        }
    }

    #[test]
    fn several_windows_keep_their_statuslines_over_the_output() {
        let (windows, areas) = open().split(SCREEN, false);
        let (panel, output) = (areas.panel.unwrap(), areas.output.unwrap());
        assert_eq!(panel.width + windows.width, SCREEN.width);
        assert_eq!(windows.col, panel.width);
        assert_eq!(panel.height, SCREEN.height);
        assert_eq!((output.col, output.width), (windows.col, windows.width));
        assert_eq!(output.row, windows.row + windows.height);
        assert_eq!(windows.height + output.height, SCREEN.height);
        assert_eq!(areas.statusline, None);
    }

    #[test]
    fn a_window_alone_has_its_statusline_under_everything() {
        let (windows, areas) = open().split(SCREEN, true);
        let (output, status) = (areas.output.unwrap(), areas.statusline.unwrap());
        assert_eq!((status.col, status.width), (0, SCREEN.width));
        assert_eq!(status.row + 1, SCREEN.row + SCREEN.height);
        assert_eq!(output.row + output.height, status.row);
        // The title is where the window would draw its statusline.
        assert_eq!(windows.row + windows.height - 1, output.row);
        assert_eq!(areas.panel.unwrap().height, SCREEN.height - 1);
    }

    #[test]
    fn a_hidden_panel_or_a_small_screen_leaves_all_to_the_windows() {
        assert_eq!(DebugView::default().split(SCREEN, true).0, SCREEN);
        let small = Rect {
            width: 50,
            height: 7,
            ..SCREEN
        };
        assert_eq!(open().split(small, true).0, small);
    }

    #[test]
    fn a_short_terminal_keeps_the_output_visible() {
        for height in 8..=13 {
            let short = Rect {
                width: 70,
                height,
                ..SCREEN
            };
            let (windows, areas) = open().split(short, true);
            let output = areas
                .output
                .expect("output should stay visible on short terminals");
            assert!(output.height >= OUTPUT_MIN_HEIGHT, "height={height}");
            assert!(
                windows.height >= 4,
                "code rows preserved at height={height}"
            );
            let status = areas.statusline.unwrap();
            assert_eq!(output.row + output.height, status.row);
        }
    }
}
