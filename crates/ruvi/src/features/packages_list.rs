//! The list of the `:packages` window: a line for each language, then one for
//! each plugin.

use ruvi_core::layout::Rect;
use ruvi_core::list_scroll::list_scroll;
use ruvi_core::packages::manager::Kind;
use ruvi_core::packages::status::{Entry, State};
use ruvi_tui::ui::{CellGrid, CellModifiers, Color, UiTheme, select_block_row};

use super::super::file_tree::display_width;
use super::layout::wrap;
use super::render::{Frame, mark, put};
use super::rows::{Language, Row, key};
use super::{Packages, Shared};

/// Least and most columns of the list.
const LIST_MIN_WIDTH: usize = 46;
const LIST_MAX_WIDTH: usize = 64;
/// Columns of the language names, and of the syntax mark under its heading.
const NAME_MIN_WIDTH: usize = 14;
const SYNTAX_WIDTH: usize = 9;
/// One line of the list.
pub(super) enum Line {
    Columns,
    Blank,
    Plugins,
    /// The index of a row among the visible ones.
    Row(usize),
}

/// "0.1.7 → 0.1.8", or the installed version alone.
pub(super) fn version_text(e: &Entry) -> String {
    let installed = e.installed.clone().unwrap_or_default();
    let available = e.available.clone().unwrap_or_default();
    match e.state {
        // A plugin's entry asks for a release range, not one version.
        State::Outdated if e.kind == Kind::Plugin => format!("{installed} (wants {available})"),
        State::Outdated => format!("{installed} → {available}"),
        State::Available => "not installed".to_owned(),
        _ => installed,
    }
}

/// The server shown on a language's row, and whether it is only a note.
fn server_name(l: &Language) -> (String, bool) {
    let present = |e: &&Entry| e.is_installed() || matches!(e.state, State::InPath(_));
    let Some(first) = l.servers.iter().find(present).or(l.servers.first()) else {
        return ("none".to_owned(), true);
    };
    if first.state == State::Unsupported {
        return ("no build here".to_owned(), true);
    }
    let more = l.servers.len() - 1;
    let name = if more == 0 {
        first.name.clone()
    } else {
        format!("{} +{more}", first.name)
    };
    (name, false)
}

pub(super) fn name_width(rows: &[Row]) -> usize {
    rows.iter()
        .filter(|r| matches!(r, Row::Language(_)))
        .map(|r| display_width(&r.title()) + 2)
        .max()
        .unwrap_or(0)
        .max(NAME_MIN_WIDTH)
}

pub(super) fn list_width(rows: &[Row]) -> u16 {
    let names = name_width(rows);
    let widest = rows
        .iter()
        .map(|r| match r {
            Row::Language(l) => names + SYNTAX_WIDTH + 3 + display_width(&server_name(l).0) + 1,
            Row::Plugin(e) => 3 + display_width(&e.name) + 2 + display_width(&version_text(e)) + 1,
        })
        .max()
        .unwrap_or(0);
    u16::try_from(widest.clamp(LIST_MIN_WIDTH, LIST_MAX_WIDTH)).unwrap_or(u16::MAX)
}

pub(super) fn lines(rows: &[Row]) -> Vec<Line> {
    let languages = rows
        .iter()
        .filter(|r| matches!(r, Row::Language(_)))
        .count();
    let mut out = Vec::new();
    if languages > 0 {
        out.push(Line::Columns);
        out.extend((0..languages).map(Line::Row));
    }
    if languages < rows.len() {
        if languages > 0 {
            out.push(Line::Blank);
        }
        out.push(Line::Plugins);
        out.extend((languages..rows.len()).map(Line::Row));
    }
    out
}

/// The text of the screen with nothing to list.
pub(super) const EMPTY: &str = "No packages installed. Install a language with `ruvi --install-grammar <lang>` and `ruvi --install-server <name>`, or list it in `ensure_installed` under [treesitter] or [servers] in config.toml.";

impl Packages {
    /// Draws the list and returns the screen row of the selection.
    pub(super) fn render_list(
        &self,
        grid: &mut CellGrid,
        frame: &Frame,
        shared: &Shared,
        theme: &UiTheme,
    ) -> Option<u16> {
        let area = frame.layout.list;
        let muted = (
            theme.block_muted_fg(),
            theme.block_bg(),
            CellModifiers::NONE,
        );
        if frame.rows.is_empty() {
            let text = if !shared.loaded {
                return None;
            } else if self.filter.is_empty() {
                EMPTY
            } else {
                "No matching packages."
            };
            for (line, row) in wrap(text, usize::from(area.width))
                .iter()
                .zip(area.row..area.row + area.height)
            {
                put(grid, row, area.col, area.col + area.width, line, muted);
            }
            return None;
        }
        let lines = lines(&frame.rows);
        let height = usize::from(area.height);
        let at = lines
            .iter()
            .position(|l| matches!(l, Line::Row(i) if *i == frame.selected))
            .unwrap_or(0);
        let scroll = list_scroll(self.list.scroll.get(), at, lines.len(), height, 0);
        self.list.scroll.set(scroll);
        self.list.clear(scroll, height, lines.len());
        let names = name_width(&frame.rows);
        let end = area.col + area.width;
        let mut selected_row = None;
        for (line, row) in lines
            .iter()
            .skip(scroll)
            .zip(area.row..area.row + area.height)
        {
            match line {
                Line::Blank => {}
                Line::Columns => {
                    let syntax = area.col + u16::try_from(names).unwrap_or(0) + 1;
                    put(grid, row, area.col + 1, end, "Languages", muted);
                    put(grid, row, syntax, end, "Syntax", muted);
                    let server = syntax + u16::try_from(SYNTAX_WIDTH).unwrap_or(0);
                    put(grid, row, server, end, "Server", muted);
                }
                Line::Plugins => {
                    let rule = "─".repeat(usize::from(area.width).saturating_sub(10));
                    put(grid, row, area.col + 1, end, "Plugins", muted);
                    put(grid, row, area.col + 9, end, &rule, muted);
                }
                Line::Row(i) => {
                    let selected = *i == frame.selected;
                    if selected {
                        selected_row = Some(row);
                    }
                    self.list.push(
                        Rect {
                            row,
                            col: area.col,
                            width: area.width,
                            height: 1,
                        },
                        *i,
                    );
                    let area = Rect {
                        row,
                        height: 1,
                        ..area
                    };
                    if let Some(entry) = frame.rows.get(*i) {
                        let bg = if selected {
                            // The bar and the fill stop where the list does,
                            // so the details keep their own color.
                            let window = frame.layout.window;
                            let part = Rect {
                                width: (area.col + area.width + 1).saturating_sub(window.col),
                                ..window
                            };
                            select_block_row(grid, row, part, theme)
                        } else {
                            theme.block_bg()
                        };
                        render_row(grid, area, entry, names, (selected, bg), shared, theme);
                    }
                }
            }
        }
        selected_row
    }
}

fn render_row(
    grid: &mut CellGrid,
    area: Rect,
    row: &Row,
    names: usize,
    (selected, bg): (bool, Color),
    shared: &Shared,
    theme: &UiTheme,
) {
    let (y, col, end) = (area.row, area.col + 1, area.col + area.width);
    let mods = if selected {
        CellModifiers::BOLD | CellModifiers::MARKED
    } else {
        CellModifiers::NONE
    };
    let plain = (theme.float_fg, bg, CellModifiers::NONE);
    let muted = (theme.block_muted_fg(), bg, CellModifiers::NONE);
    let failed = |e: &Entry| shared.failures.contains_key(&key(e));
    let offset = |n: usize| col.saturating_add(u16::try_from(n).unwrap_or(u16::MAX));
    match row {
        Row::Language(l) => {
            put(grid, y, col, end, &row.title(), (theme.float_fg, bg, mods));
            // The worst state of the grammars speaks for the syntax column.
            let grammar = l
                .grammars
                .iter()
                .find(|e| failed(e) || e.state != State::Installed)
                .or(l.grammars.first());
            if let Some(e) = grammar {
                let (glyph, color) = mark(e, failed(e), theme);
                put(
                    grid,
                    y,
                    offset(names),
                    end,
                    glyph,
                    (color, bg, CellModifiers::NONE),
                );
            }
            let server = offset(names + SYNTAX_WIDTH);
            let (name, note) = server_name(l);
            if let Some(e) = l.servers.iter().find(|e| name.starts_with(&e.name)) {
                let (glyph, color) = mark(e, failed(e), theme);
                put(
                    grid,
                    y,
                    server,
                    end,
                    glyph,
                    (color, bg, CellModifiers::NONE),
                );
            }
            let missing = l.servers.iter().all(|e| e.state == State::Available);
            let style = if note || missing { muted } else { plain };
            put(grid, y, server + 2, end, &name, style);
        }
        Row::Plugin(e) => {
            let (glyph, color) = mark(e, failed(e), theme);
            put(grid, y, col, end, glyph, (color, bg, CellModifiers::NONE));
            put(grid, y, col + 2, end, &e.name, (theme.float_fg, bg, mods));
            let version = version_text(e);
            let width = u16::try_from(display_width(&version) + 1).unwrap_or(u16::MAX);
            let after = col + 2 + u16::try_from(display_width(&e.name) + 2).unwrap_or(0);
            let start = end.saturating_sub(width).max(after);
            put(grid, y, start, end, &version, muted);
        }
    }
}
