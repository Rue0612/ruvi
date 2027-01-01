//! A page of a question as others will see it: a title, and Markdown.
//!
//! Only headings, items and code lose their marks, which are then a color, a
//! weight and a bullet. Everything else stays as it is written: a link shows
//! where it goes, and a comment that GitHub hides is there to read.

use super::{Ink, Span, plain};

/// What an item of a list starts with.
const BULLET: &str = "• ";
/// Most marks of a heading.
const MAX_HEADING: usize = 6;
/// Most spaces before a heading: after more it is code.
const MAX_HEADING_INDENT: usize = 3;

/// One line of Markdown, without its marks.
pub(super) struct Marked {
    /// Starts the line; its other rows have blanks there.
    pub(super) bullet: &'static str,
    pub(super) spans: Vec<Span>,
}

/// Whether the marks of `page` mean the same on each line alone as in all of
/// it. When they don't, all of them stay.
pub(super) fn has_plain_marks(page: &[String]) -> bool {
    page.iter().all(|line| {
        let ticks = line.matches('`').count();
        ticks % 2 == 0
            && !line.contains("``")
            && !line.contains("\\`")
            && !line.trim_start().starts_with("~~~")
    })
}

/// `line` of a page whose marks are `plain_marks`.
pub(super) fn marked(line: &str, plain_marks: bool) -> Marked {
    let text = line.trim_start_matches(' ');
    let indent = line.len() - text.len();
    let whole = |bullet, text: &str, ink| Marked {
        bullet,
        spans: vec![(plain(text), ink)],
    };
    if !plain_marks {
        return whole("", text, Ink::Text);
    }
    if indent <= MAX_HEADING_INDENT
        && let Some(heading) = heading(text)
    {
        return Marked {
            bullet: "",
            spans: code(&plain(heading), Ink::Heading),
        };
    }
    let item = ["- ", "* ", "+ "]
        .iter()
        .find_map(|mark| text.strip_prefix(mark));
    let (bullet, text) = item.map_or(("", text), |item| (BULLET, item));
    Marked {
        bullet,
        spans: code(&plain(text), Ink::Text),
    }
}

/// What the heading `text` says, if it is one.
fn heading(text: &str) -> Option<&str> {
    let rest = text.trim_start_matches('#');
    let marks = text.len() - rest.len();
    let is_heading = (1..=MAX_HEADING).contains(&marks) && rest.starts_with(' ');
    is_heading.then_some(rest)
}

/// `text` in `ink`, and what is between two backticks as code.
fn code(text: &str, ink: Ink) -> Vec<Span> {
    let parts = text.split('`').enumerate();
    let parts = parts.map(|(at, part)| {
        let ink = if at % 2 == 0 { ink } else { Ink::Code };
        (part.to_owned(), ink)
    });
    parts.filter(|(part, _)| !part.is_empty()).collect()
}
