//! One box of a tree map: its bar, its title, the line under it with Ruvi's
//! own mark (decision 0130), and its explanation.

use ruvi_core::flow::map::{GroupTone, MapBox, MapBoxKind, hidden_label, text_width};
use ruvi_core::flow::{FlowMark, FlowNodeKind, FlowSpan, FlowStyle, MarkPlace};

use crate::ui::PluginRole;
use crate::ui::grid::{CellGrid, CellModifiers, Color};
use crate::ui::render::UiTheme;

use super::card_ink::{BLOCK_BAR, Ink, Paint};
use super::kind_color;
use super::layers::style_color;
use super::map::{Canvas, Style, put, put_map_text};

/// The solid line on the left edge of every active box.
const BOX_LINE: &str = "┃";
/// The dashed line on the left edge of a dimmed box (non-color cue).
const BOX_LINE_DIMMED: &str = "┆";
/// Columns from a box's left line to its text.
const TEXT_INSET: usize = 3;
/// The same for boxes drawn as blocks, as in the cards of a board.
const BLOCK_TEXT_INSET: usize = 2;

/// Draws one box.
struct BoxPen<'a> {
    b: &'a MapBox,
    paint: Paint,
    /// How all of it is styled: selected, or left out by the filter.
    mods: CellModifiers,
    canvas: Canvas,
    theme: &'a UiTheme,
}

pub(super) fn draw_box(b: &MapBox, canvas: Canvas, grid: &mut CellGrid, theme: &UiTheme) {
    if b.is_label {
        draw_heading(b, canvas, grid, theme);
        return;
    }
    let mods = if b.selected {
        CellModifiers::MARKED
    } else if b.dimmed {
        CellModifiers::DIM
    } else {
        CellModifiers::NONE
    };
    let waits = mark_of(b) == Some(FlowMark::CanRun);
    let pen = BoxPen {
        b,
        paint: Paint::new(b.selected, waits, theme.map.node_bg, theme),
        mods,
        canvas,
        theme,
    };
    pen.draw(grid);
}

/// Words on the map's own background, with the text under them.
fn draw_heading(b: &MapBox, canvas: Canvas, grid: &mut CellGrid, theme: &UiTheme) {
    let (fg, weight) = match b.style {
        FlowStyle::Default => (theme.fg, CellModifiers::BOLD),
        style => (style_color(style, theme), CellModifiers::NONE),
    };
    let _ = put_map_text(grid, canvas, (b.x, b.y), &b.title, (fg, theme.bg, weight));
    let plain = (theme.fg, theme.bg, CellModifiers::NONE);
    let first = b.y + usize::from(!b.title.is_empty());
    for (i, text) in b.body.iter().enumerate() {
        let _ = put_map_text(grid, canvas, (b.x, first + i), text, plain);
    }
}

fn mark_of(b: &MapBox) -> Option<FlowMark> {
    b.mark.as_ref().map(|m| m.mark)
}

impl BoxPen<'_> {
    fn draw(&self, grid: &mut CellGrid) {
        let (b, bg) = (self.b, self.paint.bg);
        let (bar, inset) = if self.paint.ink == Ink::Styled {
            (BOX_LINE, TEXT_INSET)
        } else {
            (BLOCK_BAR, BLOCK_TEXT_INSET)
        };
        let bar = if b.dimmed { BOX_LINE_DIMMED } else { bar };
        let bar_fg = self.bar_fg();
        let plain = (self.paint.ink.plain(self.theme), bg, self.mods);
        // Only the title of a row is a block: its text reads as the others'.
        let text = if b.row_end.is_some() {
            let own = Paint::new(false, false, self.theme.map.node_bg, self.theme);
            (own.ink.plain(self.theme), own.bg, CellModifiers::NONE)
        } else {
            plain
        };
        for y in b.y..b.y + b.height {
            let fill = if y == b.y { plain } else { text };
            for x in b.x..b.x + b.width {
                put(grid, self.canvas, (x, y), " ", fill);
            }
            let bar_bg = if y > b.y && b.row_end.is_some() {
                text.1
            } else {
                self.paint.bar_bg
            };
            let style = (bar_fg, bar_bg, self.mods);
            put(grid, self.canvas, (b.x, y), bar, style);
        }
        let left = b.x + inset;
        self.draw_title(left, grid);
        self.draw_row_end(grid);
        if b.has_note() {
            self.draw_note(left, grid);
        }
        let first = b.y + 1 + usize::from(b.has_note());
        for (i, line) in b.body.iter().enumerate() {
            let _ = put_map_text(grid, self.canvas, (left, first + i), line, text);
        }
    }

    /// Most nodes only explain, so theirs is gray and a color means something.
    /// The line keeps its color when the box is selected, so a risk or a proof
    /// keeps its color while it is read.
    fn bar_fg(&self) -> Color {
        let (b, theme) = (self.b, self.theme);
        if b.dimmed {
            return theme.plugin_fg(PluginRole::Muted);
        }
        // The selected block hides the fill, so the bar says that it waits.
        if theme.map.blocks && b.selected && mark_of(b) == Some(FlowMark::CanRun) {
            return theme.waiting_block().1;
        }
        if b.style != FlowStyle::Default {
            return style_color(b.style, theme);
        }
        match b.kind {
            // As a block, only a card that hides one says what is in it.
            MapBoxKind::Group {
                hidden: 0,
                tone: GroupTone::Risk,
            } if theme.map.blocks => theme.map.group_fg,
            MapBoxKind::Group { tone, .. } => match tone {
                GroupTone::Plain => theme.map.group_fg,
                GroupTone::Ok => kind_color(FlowNodeKind::Tip, theme),
                GroupTone::Risk => kind_color(FlowNodeKind::Risk, theme),
            },
            MapBoxKind::More
            | MapBoxKind::Open
            | MapBoxKind::Tab
            | MapBoxKind::OpenTab
            | MapBoxKind::Beside
            | MapBoxKind::Node(FlowNodeKind::Explain) => theme.plugin_fg(PluginRole::Muted),
            MapBoxKind::Node(kind) => kind_color(kind, theme),
        }
    }

    fn title_style(&self) -> Style {
        let (b, paint, theme) = (self.b, self.paint, self.theme);
        let mark = mark_of(b);
        let is_done = paint.ink == Ink::Calm
            && matches!(mark, Some(FlowMark::Accepted | FlowMark::LooksGood));
        let fg = if b.selected {
            theme.map.selected_fg
        } else if is_done {
            paint.ink.of(FlowStyle::Muted, paint.bg, theme).0
        } else {
            paint.ink.plain(theme)
        };
        let mut mods = self.mods;
        // Bold tells the title from the line under it.
        if b.selected || ((b.has_note() || b.row_end.is_some()) && !is_done) {
            mods |= CellModifiers::BOLD;
        }
        if mark == Some(FlowMark::Rejected) {
            mods |= CellModifiers::CROSSED;
        }
        (fg, paint.bg, mods)
    }

    fn draw_title(&self, left: usize, grid: &mut CellGrid) {
        let (b, theme) = (self.b, self.theme);
        let title = self.title_style();
        let mut at = put_map_text(grid, self.canvas, (left, b.y), &b.title, title);
        if let MapBoxKind::Group { hidden, .. } = b.kind
            && hidden > 0
        {
            let fg = match self.paint.ink {
                Ink::Styled => theme.map.group_fg,
                ink => ink.plain(theme),
            };
            let count = (fg, self.paint.bg, self.mods | CellModifiers::BOLD);
            at = put_map_text(grid, self.canvas, (at, b.y), &hidden_label(hidden), count);
        }
        if let Some(mark) = b.mark.as_ref().filter(|m| m.place == MarkPlace::Title) {
            let plain = (self.paint.ink.plain(theme), self.paint.bg, self.mods);
            at = put_map_text(grid, self.canvas, (at, b.y), mark.lead, plain);
            let style = match self.paint.ink {
                Ink::Styled => self.mark_text(mark.mark),
                _ => plain,
            };
            let _ = put_map_text(grid, self.canvas, (at, b.y), &mark.text, style);
        }
    }

    /// What is at the right end of a row, from the end: Ruvi's mark, then the
    /// words before it.
    fn draw_row_end(&self, grid: &mut CellGrid) {
        let b = self.b;
        let Some(words) = &b.row_end else {
            return;
        };
        let mut end = b.x + b.width;
        if let Some(mark) = b.mark.as_ref().filter(|m| m.place == MarkPlace::End) {
            end = end.saturating_sub(text_width(&mark.text));
            let style = self.mark_style(mark.mark);
            let _ = put_map_text(grid, self.canvas, (end, b.y), &mark.text, style);
        }
        let cells: usize = words.iter().map(|span| text_width(&span.text)).sum();
        let mut at = end.saturating_sub(cells + 1);
        for span in words {
            let style = self.text_style(span.style);
            at = put_map_text(grid, self.canvas, (at, b.y), &span.text, style);
        }
    }

    fn draw_note(&self, left: usize, grid: &mut CellGrid) {
        let row = self.b.y + 1;
        let mut at = left;
        for span in &self.b.note {
            at = put_map_text(
                grid,
                self.canvas,
                (at, row),
                &span.text,
                self.note_style(span),
            );
        }
        let Some(mark) = self.b.mark.as_ref().filter(|m| m.place == MarkPlace::Note) else {
            return;
        };
        let lead = self.text_style(FlowStyle::Muted);
        at = put_map_text(grid, self.canvas, (at, row), mark.lead, lead);
        let style = self.mark_style(mark.mark);
        let _ = put_map_text(grid, self.canvas, (at, row), &mark.text, style);
    }

    /// The text of a note that is muted, or in its card's style, says the kind
    /// of change, so it has the color of the bar. Where it has none, as once
    /// answered, a removal isn't a warning either.
    fn note_style(&self, span: &FlowSpan) -> Style {
        let is_kind = [FlowStyle::Muted, self.b.style].contains(&span.style);
        match (self.kind_ink(), span.style) {
            (Some(style), _) if is_kind => style,
            (None, FlowStyle::Risk) if is_kind && self.paint.ink == Ink::Calm => {
                self.text_style(FlowStyle::Muted)
            }
            (_, style) => self.text_style(style),
        }
    }

    /// The color of the bar for text, darker or lighter until it reads on the
    /// box, as on a match of the search (decision 0126). An answered change is
    /// calmer, on the fill of what waits the text is dark, and the color of a
    /// warning is only for what waits.
    fn kind_ink(&self) -> Option<Style> {
        let (b, paint, theme) = (self.b, self.paint, self.theme);
        let answered = mark_of(b).is_some_and(FlowMark::is_answer);
        let weight = match paint.ink {
            Ink::Block(_) if b.selected => CellModifiers::BOLD,
            Ink::Calm if !answered && !b.dimmed => CellModifiers::NONE,
            _ => return None,
        };
        if matches!(
            b.style,
            FlowStyle::Default | FlowStyle::Muted | FlowStyle::Warn
        ) {
            return None;
        }
        let fg = theme.letter_on(style_color(b.style, theme), paint.bg);
        Some((fg, paint.bg, self.mods | weight))
    }

    fn text_style(&self, style: FlowStyle) -> Style {
        let (ink, bg, theme) = (self.paint.ink, self.paint.bg, self.theme);
        let (fg, weight) = match (ink, style) {
            (Ink::Styled, FlowStyle::Default) => (theme.fg, CellModifiers::NONE),
            (Ink::Styled, style) => (style_color(style, theme), CellModifiers::NONE),
            (ink, style) => ink.of(style, bg, theme),
        };
        (fg, bg, self.mods | weight)
    }

    /// A mark with its words: an answer is a block of its own color, also on
    /// the selected box.
    fn mark_style(&self, mark: FlowMark) -> Style {
        let (ink, theme) = (self.paint.ink, self.theme);
        let bold = self.mods | CellModifiers::BOLD;
        match (ink, mark) {
            (Ink::Styled, _) => self.mark_text(mark),
            (ink, FlowMark::CanRun) => (ink.plain(theme), self.paint.bg, bold),
            (_, FlowMark::Accepted | FlowMark::LooksGood) => {
                let (fg, bg) = theme.accepted_block();
                (fg, bg, bold)
            }
            (_, FlowMark::Rejected | FlowMark::NeedsChange) => {
                let (fg, bg) = theme.rejected_block();
                (fg, bg, bold)
            }
        }
    }

    /// A mark in a theme without blocks: a text in the color of its state.
    fn mark_text(&self, mark: FlowMark) -> Style {
        let role = match mark {
            FlowMark::CanRun => PluginRole::Warn,
            FlowMark::Accepted | FlowMark::LooksGood => PluginRole::Ok,
            FlowMark::Rejected | FlowMark::NeedsChange => PluginRole::Error,
        };
        let bold = self.mods | CellModifiers::BOLD;
        (self.theme.plugin_fg(role), self.paint.bg, bold)
    }
}
