//! The panel with the details of the selected row.

use ruvi_core::layout::Rect;
use ruvi_core::packages::manager::Kind;
use ruvi_core::packages::status::{Entry, State};
use ruvi_tui::ui::{CellGrid, CellModifiers, Color, UiTheme};

use super::super::file_tree::display_width;
use super::Shared;
use super::info::Info;
use super::layout::wrap;
use super::list::version_text;
use super::render::{fill, put};
use super::rows::{Row, key};

/// Blank columns inside the panel, at each side.
const MARGIN: u16 = 2;
/// Columns of the labels `Version`, `From` and `Files`.
const LABEL_WIDTH: usize = 9;
/// What each kind of package gives.
const SYNTAX_GIVES: &str = "Colors and folds.";
const SERVER_GIVES: &str = "Errors, completion, docs and rename.";

#[derive(Clone, Debug)]
enum Piece {
    Text(String, Style),
    /// A label and its value, cut to one line.
    Field(&'static str, String),
    /// A heading with a rule after it.
    Heading(&'static str),
    Blank,
}

#[derive(Clone, Copy, Debug)]
enum Style {
    Plain,
    Strong,
    Ok,
    Outdated,
    Failed,
}

/// The details of one row, cut to the panel's width.
pub(super) struct Panel {
    pieces: Vec<Piece>,
}

impl Panel {
    /// Rows the panel takes, with its margins and the line of its keys.
    pub(super) fn rows(&self) -> u16 {
        u16::try_from(self.pieces.len() + 4).unwrap_or(u16::MAX)
    }

    pub(super) fn render(
        &self,
        grid: &mut CellGrid,
        area: Rect,
        scroll: usize,
        theme: &UiTheme,
    ) -> (usize, usize) {
        let bg = theme.float_bg;
        fill(grid, area, theme.float_fg, bg);
        let left = area.col + MARGIN;
        let end = area.col + area.width.saturating_sub(MARGIN);
        let width = usize::from(end.saturating_sub(left));
        let muted = (theme.block_muted_fg(), bg, CellModifiers::NONE);
        let bottom = area.row + area.height;
        // The last two rows are a blank line and the keys.
        let content_start = area.row + 1;
        let content_end = bottom.saturating_sub(2).max(content_start);
        let visible_rows = usize::from(content_end.saturating_sub(content_start));
        let clamped = scroll.min(self.pieces.len().saturating_sub(visible_rows));
        if width > 0 && visible_rows > 0 && self.pieces.len() > visible_rows {
            let first = clamped + 1;
            let last = (clamped + visible_rows).min(self.pieces.len());
            let cue = cut(&format!("{first}–{last} of {}", self.pieces.len()), width);
            let cue_w = u16::try_from(display_width(&cue)).unwrap_or(0);
            let col = end.saturating_sub(cue_w).max(left);
            put(grid, area.row, col, end, &cue, muted);
        }
        for (piece, row) in self
            .pieces
            .iter()
            .skip(clamped)
            .zip(content_start..content_end)
        {
            match piece {
                Piece::Blank => {}
                Piece::Heading(title) => {
                    let used = display_width(title) + 1;
                    let rule = "─".repeat(width.saturating_sub(used));
                    put(grid, row, left, end, title, muted);
                    let at = left + u16::try_from(used).unwrap_or(0);
                    put(grid, row, at, end, &rule, muted);
                }
                Piece::Field(label, value) => {
                    put(grid, row, left, end, label, muted);
                    let at = left + u16::try_from(LABEL_WIDTH).unwrap_or(0);
                    let style = (theme.float_fg, bg, CellModifiers::NONE);
                    let value = cut(value, usize::from(end.saturating_sub(at)));
                    put(grid, row, at, end, &value, style);
                }
                Piece::Text(text, style) => {
                    let (color, mods): (Color, CellModifiers) = match style {
                        Style::Plain => (theme.float_fg, CellModifiers::NONE),
                        Style::Strong => (theme.float_title_fg, CellModifiers::BOLD),
                        Style::Ok => (theme.packages_ok_fg, CellModifiers::NONE),
                        Style::Outdated => (theme.packages_outdated_fg, CellModifiers::NONE),
                        Style::Failed => (theme.packages_failed_fg, CellModifiers::NONE),
                    };
                    put(grid, row, left, end, text, (color, bg, mods));
                }
            }
        }
        if area.height >= 3 {
            let row = bottom - 2;
            let strong = (theme.dialog_key_fg, bg, CellModifiers::BOLD);
            put(grid, row, left, end, "X", strong);
            put(grid, row, left + 2, end, "remove", muted);
            put(grid, row, left + 11, end, "r", strong);
            put(grid, row, left + 13, end, "go back a version", muted);
        }
        (clamped, visible_rows)
    }
}

/// `text` in at most `width` columns, with `…` where it was cut.
fn cut(text: &str, width: usize) -> String {
    if display_width(text) <= width {
        return text.to_owned();
    }
    let mut out = String::new();
    for c in text.chars() {
        out.push(c);
        if display_width(&out) >= width {
            out.pop();
            break;
        }
    }
    out.push('…');
    out
}

/// The one line that sums up the row.
fn summary(row: &Row, shared: &Shared) -> (&'static str, Style) {
    let parts = row.parts();
    if parts.iter().any(|e| shared.failures.contains_key(&key(e))) {
        return ("✗ failed", Style::Failed);
    }
    if parts.iter().any(|e| e.state == State::Outdated) {
        return ("↑ update available", Style::Outdated);
    }
    if parts.iter().any(|e| e.state == State::Available) {
        return ("· not all installed", Style::Outdated);
    }
    if parts.iter().any(|e| e.state == State::Unsupported) {
        return ("· no build for this platform", Style::Outdated);
    }
    ("✓ everything installed", Style::Ok)
}

struct Builder<'a> {
    pieces: Vec<Piece>,
    shared: &'a Shared,
    width: usize,
}

impl Builder<'_> {
    fn text(&mut self, text: &str, style: Style) {
        let lines = wrap(text, self.width);
        self.pieces
            .extend(lines.into_iter().map(|l| Piece::Text(l, style)));
    }

    /// Where the package stands, when its row's summary does not say it.
    fn state(&mut self, e: &Entry) {
        match &e.state {
            State::InPath(_) => self.text("Found in PATH; Ruvi uses it.", Style::Plain),
            State::Unlisted => {
                self.text(
                    &format!("Installed, {}.", e.status_label()),
                    Style::Outdated,
                );
            }
            State::Unsupported => self.text("No build for this platform.", Style::Plain),
            _ => {}
        }
        if let Some(error) = self.shared.failures.get(&key(e)) {
            self.text(error, Style::Failed);
        }
    }

    fn version(&mut self, e: &Entry) {
        let version = version_text(e);
        if !version.is_empty() && e.state != State::Available {
            self.pieces.push(Piece::Field("Version", version));
        }
    }

    fn source(&mut self, info: &Info) {
        if let Some(from) = &info.from {
            self.pieces.push(Piece::Field("From", from.clone()));
        }
    }

    fn package(&mut self, e: &Entry) {
        let info = self.shared.info.get(&key(e)).cloned().unwrap_or_default();
        self.pieces.push(Piece::Blank);
        match e.kind {
            Kind::Grammar => {
                self.pieces.push(Piece::Heading("Syntax"));
                self.text(SYNTAX_GIVES, Style::Plain);
                self.state(e);
                self.version(e);
                self.source(&info);
            }
            Kind::Server => {
                self.pieces.push(Piece::Heading("Server"));
                self.text(&e.name, Style::Strong);
                self.text(SERVER_GIVES, Style::Plain);
                self.state(e);
                self.version(e);
                self.source(&info);
            }
            Kind::Plugin => {
                if let Some(description) = &info.description {
                    self.text(description, Style::Plain);
                }
                self.state(e);
                self.version(e);
                self.source(&info);
                self.pieces.push(Piece::Blank);
                self.pieces.push(Piece::Heading("Permissions"));
                if info.permissions.is_empty() {
                    self.text("None granted in config.toml.", Style::Plain);
                } else {
                    self.text(&info.permissions.join(", "), Style::Plain);
                }
            }
        }
    }

    fn files(&mut self, row: &Row) {
        let files: Vec<String> = row
            .parts()
            .iter()
            .filter_map(|e| self.shared.info.get(&key(e)))
            .flat_map(|i| i.files.clone())
            .collect();
        if !files.is_empty() {
            self.pieces.push(Piece::Blank);
            self.pieces.push(Piece::Field("Files", files.join(" ")));
        }
    }
}

pub(super) fn panel(row: &Row, shared: &Shared, width: usize) -> Panel {
    let mut builder = Builder {
        pieces: Vec::new(),
        shared,
        width: width.saturating_sub(usize::from(2 * MARGIN)).max(1),
    };
    builder.text(&row.title(), Style::Strong);
    let (text, style) = summary(row, shared);
    builder.text(text, style);
    for entry in row.parts() {
        builder.package(entry);
    }
    builder.files(row);
    Panel {
        pieces: builder.pieces,
    }
}
