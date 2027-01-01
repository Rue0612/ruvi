//! The text of a choice dialog, as its rows show it.

use ruvi_core::overlays::{BLANK_PATTERN, DialogKind, DialogLook, DialogSnapshot, DialogWindow};

use crate::ui::block::{RIGHT_PAD, TEXT_AT, fill_page_row};
use crate::ui::grid::{CellGrid, CellModifiers};
use crate::ui::overlays::{put_spans, width};
use crate::ui::render::{PluginRole, UiTheme};
use crate::ui::responsive::wrap_styled_spans;
use crate::ui::sanitize::sanitize_text;

#[path = "dialog_page.rs"]
mod page;
use page::{Marked, has_plain_marks, marked};

/// Widest text of a dialog, without the block's edges.
pub(super) const MAX_TEXT_WIDTH: usize = 64;
/// The same of one that shows a page, which is wider than a question.
pub(super) const MAX_PAGE_WIDTH: usize = 76;
/// Fewest columns for what a fact is, beside its name.
const LEAST_BESIDE_NAME: usize = 24;

/// What a [`DialogKind::Danger`] question says before its text.
pub(super) const DIALOG_DANGER: &str = "Can't be undone";

/// `paragraph` as it is drawn: a character that can't be seen is its code,
/// and any run of blanks is one space. Its width is the one on the screen, and
/// it begins a new row only where the last one is full.
pub(super) fn plain(paragraph: &str) -> String {
    let shown = sanitize_text(paragraph);
    let words = shown.split(|c: char| c.is_whitespace() || c == BLANK_PATTERN);
    let words: Vec<_> = words.filter(|word| !word.is_empty()).collect();
    words.join(" ")
}

/// Before every row of a list, so that none looks like a paragraph.
const LIST_INDENT: &str = "  ";

/// Most spaces kept at the start of a list's row, as of a text under its item.
const MAX_OWN_INDENT: usize = 8;

/// The spaces that the list row `paragraph` starts with, as far as they are
/// shown in `room` columns.
fn own_indent(paragraph: &str, room: usize) -> usize {
    let spaces = paragraph.len() - paragraph.trim_start_matches(' ').len();
    spaces.min(MAX_OWN_INDENT).min(room / 2)
}

/// What a text in a question is, which gives it its color.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Ink {
    Text,
    /// Part of [`DIALOG_DANGER`], which has the color of the title.
    Warning,
    /// The name of a fact.
    Name,
    /// The title of a page.
    Title,
    Heading,
    Code,
    /// How the question goes on, and the keys that go there.
    More,
    Key,
}

/// A text and what it is.
pub(super) type Span = (String, Ink);

/// One line of the question.
#[derive(Debug, Default)]
pub(super) struct Line {
    pub(super) spans: Vec<Span>,
    /// Whether it is on a [`DialogLook::Page`], which has its own background.
    pub(super) on_page: bool,
}

impl Line {
    fn new(spans: Vec<Span>) -> Self {
        Self {
            spans,
            on_page: false,
        }
    }

    /// Columns it needs, with the edges of its page.
    pub(super) fn width(&self) -> usize {
        let text: usize = self.spans.iter().map(|(text, _)| width(text)).sum();
        text + if self.on_page { PAGE_EDGES } else { 0 }
    }
}

/// Columns of a page before and after its text.
const PAGE_EDGES: usize = (TEXT_AT + RIGHT_PAD) as usize;
/// Between the names of facts and what they are.
const NAME_GAP: usize = 2;

/// The name of the fact `paragraph`, and what it is.
fn fact(paragraph: &str) -> (&str, &str) {
    paragraph.split_once(": ").unwrap_or(("", paragraph))
}

/// Columns before what the `facts` are.
fn names_width(facts: &[String]) -> usize {
    let names = facts.iter().map(|it| width(&plain(fact(it).0)));
    names.max().unwrap_or(0) + NAME_GAP
}

/// The parts of `dialog` in order, with every other paragraph on its own.
fn parts(dialog: &DialogSnapshot) -> Vec<(&[String], Option<DialogLook>)> {
    let body = &dialog.body;
    let mut parts = Vec::new();
    let mut at = 0;
    while at < body.len() {
        let part = dialog.parts.iter().find(|(part, _)| part.contains(&at));
        let (end, look) = part.map_or((at + 1, None), |(part, look)| (part.end, Some(*look)));
        let end = end.min(body.len());
        parts.push((&body[at..end], look));
        at = end;
    }
    parts
}

/// Columns that the body of `dialog` needs to have each paragraph on one row,
/// up to the widest text a dialog can have.
pub(super) fn widest(dialog: &DialogSnapshot) -> usize {
    let widest = |(part, look): (&[String], Option<DialogLook>)| {
        let whole = |it: &String| own_indent(it, usize::MAX) + width(&plain(it));
        let value = |it: &String| width(&plain(fact(it).1));
        let most = |widths: &dyn Fn(&String) -> usize| part.iter().map(widths).max().unwrap_or(0);
        match look {
            None => most(&|it| width(&plain(it))).min(MAX_TEXT_WIDTH),
            Some(DialogLook::List) => (width(LIST_INDENT) + most(&whole)).min(MAX_TEXT_WIDTH),
            Some(DialogLook::Facts) => (names_width(part) + most(&value)).min(MAX_PAGE_WIDTH),
            Some(DialogLook::Page) => (PAGE_EDGES + most(&whole)).min(MAX_PAGE_WIDTH),
        }
    };
    parts(dialog).into_iter().map(widest).max().unwrap_or(0)
}

/// `spans` in rows of `room` columns, each after `before` columns of blanks;
/// the first has `start` in them instead.
fn wrapped(spans: &[Span], start: &[Span], before: usize, room: usize) -> Vec<Line> {
    let spans: Vec<_> = spans.iter().map(|(text, ink)| (&**text, *ink)).collect();
    let rows = wrap_styled_spans(&spans, room.saturating_sub(before).max(1));
    let rows = rows.into_iter().enumerate().map(|(at, row)| {
        let mut line = if at == 0 { start.to_vec() } else { Vec::new() };
        let used: usize = line.iter().map(|(text, _)| width(text)).sum();
        line.push((" ".repeat(before.saturating_sub(used)), Ink::Text));
        line.extend(row);
        Line::new(line)
    });
    rows.collect()
}

fn paragraph(text: &str, ink: Ink, room: usize) -> Vec<Line> {
    wrapped(&[(plain(text), ink)], &[], 0, room)
}

fn list(items: &[String], room: usize) -> Vec<Line> {
    let row = |item: &String| {
        let indent = width(LIST_INDENT);
        let indent = indent + own_indent(item, room.saturating_sub(indent).max(1));
        wrapped(&[(plain(item), Ink::Text)], &[], indent, room)
    };
    items.iter().flat_map(row).collect()
}

/// Facts side by side with their names, or under them when that leaves too
/// little for what they are.
fn facts(facts: &[String], room: usize) -> Vec<Line> {
    let names = names_width(facts);
    let beside = names + LEAST_BESIDE_NAME <= room;
    let row = |it: &String| {
        let (name, value) = fact(it);
        let name = (plain(name), Ink::Name);
        let value = [(plain(value), Ink::Text)];
        if beside {
            return wrapped(&value, &[name], names, room);
        }
        let mut lines = Vec::new();
        if !name.0.is_empty() {
            lines = wrapped(&[name], &[], 0, room);
        }
        lines.extend(wrapped(&value, &[], width(LIST_INDENT), room));
        lines
    };
    facts.iter().flat_map(row).collect()
}

/// A page: its title and its Markdown, with an empty row at both ends.
fn page(text: &[String], room: usize) -> Vec<Line> {
    let Some((title, text)) = text.split_first() else {
        return Vec::new();
    };
    let room = room.saturating_sub(PAGE_EDGES).max(1);
    let mut lines = vec![Line::default()];
    lines.extend(paragraph(title, Ink::Title, room));
    let plain_marks = has_plain_marks(text);
    for line in text {
        let Marked { bullet, spans } = marked(line, plain_marks);
        let indent = own_indent(line, room);
        let start = format!("{}{bullet}", " ".repeat(indent));
        let before = width(&start);
        lines.extend(wrapped(&spans, &[(start, Ink::Text)], before, room));
    }
    lines.push(Line::default());
    for line in &mut lines {
        line.on_page = true;
    }
    lines
}

/// The lines of the question, wrapped at `text_width`; an empty one separates
/// what it is made of, and a list follows its paragraph without one.
pub(super) fn question(dialog: &DialogSnapshot, text_width: usize) -> Vec<Line> {
    let mut lines = Vec::new();
    if dialog.kind == DialogKind::Danger {
        lines = paragraph(DIALOG_DANGER, Ink::Warning, text_width);
    }
    for (part, look) in parts(dialog) {
        if !lines.is_empty() && look != Some(DialogLook::List) {
            lines.push(Line::default());
        }
        lines.extend(match look {
            None => paragraph(&part[0], Ink::Text, text_width),
            Some(DialogLook::List) => list(part, text_width),
            Some(DialogLook::Facts) => facts(part, text_width),
            Some(DialogLook::Page) => page(part, text_width),
        });
    }
    lines
}

/// Draws a line of a question of `kind` at `at`, over `room` columns when it
/// is on a page.
pub(super) fn draw_line(
    line: &Line,
    kind: DialogKind,
    at: (u16, u16),
    room: usize,
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    let (row, col) = at;
    let cells = u16::try_from(room).unwrap_or(u16::MAX);
    let (bg, start) = if line.on_page {
        fill_page_row(grid, (row, col), cells, theme);
        (theme.page_bg(), TEXT_AT)
    } else {
        (theme.block_bg(), 0)
    };
    let look = |ink: Ink| match ink {
        Ink::Text => (theme.float_fg, CellModifiers::NONE),
        Ink::Warning => (
            theme.care_fg(kind).unwrap_or(theme.float_fg),
            CellModifiers::BOLD,
        ),
        Ink::Name => (theme.plugin_fg(PluginRole::Muted), CellModifiers::NONE),
        Ink::Title => (theme.float_fg, CellModifiers::BOLD),
        Ink::Heading => (theme.plugin_fg(PluginRole::Accent), CellModifiers::BOLD),
        Ink::More => (theme.more_msg_fg, CellModifiers::NONE),
        Ink::Key => (theme.dialog_key_fg, CellModifiers::BOLD),
        Ink::Code => (theme.plugin_fg(PluginRole::Info), CellModifiers::NONE),
    };
    let spans = line.spans.iter().map(|(text, ink)| {
        let (fg, modifiers) = look(*ink);
        (text.clone(), theme.readable(fg, bg), modifiers)
    });
    let spans: Vec<_> = spans.collect();
    let room = room.saturating_sub(usize::from(start));
    put_spans(grid, row, col + start, &spans, room, bg);
}

/// How much of the question is still below, and the keys that go there. `None`
/// once only answers are on the screen, where the keys go instead.
pub(super) fn position_text(
    window: DialogWindow,
    answerable: bool,
    text_width: usize,
) -> Option<Vec<Span>> {
    if window.first >= window.lines {
        return None;
    }
    let below = window.lines.saturating_sub(window.first + window.visible);
    let lines = if below == 1 { "line" } else { "lines" };
    let (arrow, key_name, other) = match below {
        0 => ("\u{25b2} ", "k", "\u{2191}"),
        _ => ("\u{25bc} ", "j", "\u{2193}"),
    };
    let then = if answerable { "" } else { ", then answer" };
    let (ask, does) = match below {
        0 => ("That is all of it. Press ", " to go back up".to_owned()),
        _ => ("Press ", format!(" to read on: {below} more {lines}{then}")),
    };
    let more = |text: &str| (text.to_owned(), Ink::More);
    let key = |text: &str| (text.to_owned(), Ink::Key);
    let long = vec![
        more(arrow),
        more(ask),
        key(key_name),
        more(" or "),
        key(other),
        more(&does),
    ];
    let fits = long.iter().map(|(text, _)| width(text)).sum::<usize>() <= text_width;
    let count = if below == 0 {
        String::new()
    } else {
        format!(" {below}")
    };
    Some(if fits {
        long
    } else {
        vec![more(arrow), key(key_name), more(&count)]
    })
}

#[cfg(test)]
#[path = "dialog_text_tests.rs"]
mod tests;
