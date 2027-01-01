//! The lines between the steps of a path (decision 0093).

use ruvi_core::flow::map::{MapJoint, MapMark};
use ruvi_core::flow::{FlowStyle, JointMark};

use super::layers::style_color;
use super::map::{Canvas, put_map_text};
use crate::ui::grid::{CellGrid, CellModifiers};
use crate::ui::render::UiTheme;

/// Columns from a mark to its text.
const TEXT_COLS: usize = 3;

const fn glyph(mark: MapMark) -> &'static str {
    match mark {
        MapMark::Path(JointMark::None) => "",
        MapMark::Path(JointMark::Next) | MapMark::Way => "│",
        MapMark::Path(JointMark::Unsure) => "┆",
        MapMark::Path(JointMark::Fork) => "├─",
        MapMark::Path(JointMark::Back) => "▲",
        MapMark::LastFork => "└─",
    }
}

/// Draws `joint`, a line between two boxes.
pub(super) fn draw_joint(joint: &MapJoint, canvas: Canvas, grid: &mut CellGrid, theme: &UiTheme) {
    let mark = match joint.mark {
        // What nobody could confirm has the color of a warning too.
        MapMark::Path(JointMark::Unsure) => style_color(FlowStyle::Warn, theme),
        MapMark::Path(JointMark::Back) => style_color(FlowStyle::Ok, theme),
        _ => theme.map.link_fg,
    };
    let style = |fg| (fg, theme.bg, CellModifiers::NONE);
    let _ = put_map_text(
        grid,
        canvas,
        (joint.x, joint.y),
        glyph(joint.mark),
        style(mark),
    );
    // What decides between two ways stands out from what only follows.
    let words = match joint.mark {
        MapMark::Path(JointMark::Fork | JointMark::Unsure) | MapMark::LastFork => FlowStyle::Warn,
        _ => FlowStyle::Muted,
    };
    let text = style(style_color(words, theme));
    let at = (joint.x + TEXT_COLS, joint.y);
    let _ = put_map_text(grid, canvas, at, &joint.text, text);
}
