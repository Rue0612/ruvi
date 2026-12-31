//! The text of a float at the cursor, and what colors it.

use std::ops::Range;
#[cfg(feature = "treesitter")]
use std::time::Duration;

#[cfg(feature = "treesitter")]
use ropey::Rope;

use super::EditorState;
use crate::highlight::HighlightGroup;
#[cfg(feature = "treesitter")]
use crate::treesitter::Syntax;

/// How long coloring the code of one float may take.
#[cfg(feature = "treesitter")]
const HIGHLIGHT_BUDGET: Duration = Duration::from_millis(8);

/// What colors a line of a [`CursorFloatSnapshot`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FloatInk {
    /// The float's own color.
    Plain,
    /// A line of a diagnostic, which colors the bar beside it. The lines of
    /// the message's first one are its `head`, written in that color too.
    Diagnostic {
        /// Of the diagnostic.
        severity: crate::diagnostics::DiagnosticSeverity,
        /// Whether it is part of the message's first line.
        head: bool,
    },
    /// The empty row between two diagnostics.
    Gap,
    /// A line a change adds.
    Added,
    /// A line a change removes.
    Removed,
}

/// A float anchored below (or above) the cursor, such as the diagnostics
/// float that `]d` opens. The renderer places it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CursorFloatSnapshot {
    /// Border title.
    pub title: String,
    /// Lines, each with what colors it.
    pub lines: Vec<(FloatInk, String)>,
    /// The line drawn as selected (the completion menu's choice).
    pub selected: Option<usize>,
    /// First visible wrapped line index for non-selectable floats.
    pub scroll_offset: usize,
    /// The parts of lines drawn unlike the rest of them.
    pub spans: Vec<FloatSpan>,
}

/// A part of one line of a float, in bytes of that line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FloatSpan {
    /// Index of the line.
    pub line: usize,
    /// The bytes of the line.
    pub bytes: Range<usize>,
    /// How they are drawn.
    pub style: FloatStyle,
}

/// How a [`FloatSpan`] is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FloatStyle {
    /// A color of the code.
    Syntax(HighlightGroup),
    /// The parameter being typed.
    Current,
    /// Letters the typed word matched.
    Match,
    /// What matters less, such as a type beside a name.
    Muted,
    /// The icon of a file, by its kind in a theme's `[file_icons]`.
    FileIcon(&'static str),
    /// The icon of a folder.
    FolderIcon,
}

/// A line of documentation to show in a float.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DocLine {
    /// The line.
    pub text: String,
    /// Set when it is code: the name of its language, or nothing for that of
    /// the file.
    pub code: Option<String>,
    /// Bytes of the parameter being typed.
    pub current: Option<Range<usize>>,
}

impl EditorState {
    /// Opens documentation or a signature at the cursor, its code in the
    /// colors of its language. It closes as [`Self::open_text_float`] does.
    pub fn open_doc_float(&mut self, lines: Vec<DocLine>) {
        let mut spans = self.code_spans(&lines);
        // The current parameter keeps its colors and is marked over them.
        spans.extend(lines.iter().enumerate().filter_map(|(line, doc)| {
            let bytes = doc.current.clone()?;
            Some(FloatSpan {
                line,
                bytes,
                style: FloatStyle::Current,
            })
        }));
        let lines = lines
            .into_iter()
            .map(|doc| (FloatInk::Plain, doc.text))
            .collect();
        self.open_float(String::new(), lines, None);
        if let Some(open) = &mut self.cursor_float {
            open.float.spans = spans;
        }
    }

    /// Shows (`Some`) or hides (`None`) the signature of the call being typed.
    pub fn set_signature(&mut self, signature: Option<DocLine>) {
        let Some(doc) = signature else {
            self.signature = None;
            return;
        };
        let text = (FloatInk::Plain, doc.text.clone());
        // Each letter typed shows the same signature again: its colors stay.
        let shown = self.signature.take();
        let shown = shown.filter(|shown| shown.lines.first() == Some(&text));
        let mut spans = match shown {
            Some(shown) => shown.spans,
            None => self.code_spans(std::slice::from_ref(&doc)),
        };
        spans.retain(|span| span.style != FloatStyle::Current);
        spans.extend(doc.current.map(|bytes| FloatSpan {
            line: 0,
            bytes,
            style: FloatStyle::Current,
        }));
        self.signature = Some(CursorFloatSnapshot {
            title: String::new(),
            lines: vec![text],
            selected: None,
            scroll_offset: 0,
            spans,
        });
    }

    /// Whether the signature of a call shows.
    #[must_use]
    pub const fn signature_shown(&self) -> bool {
        self.signature.is_some()
    }

    /// The syntax colors of the blocks of code among `lines`.
    fn code_spans(&self, lines: &[DocLine]) -> Vec<FloatSpan> {
        let mut spans = Vec::new();
        let mut first = 0;
        for block in lines.chunk_by(|a, b| a.code == b.code) {
            if let Some(language) = block[0].code.as_deref() {
                spans.extend(self.block_spans(block, first, language));
            }
            first += block.len();
        }
        spans
    }

    /// No colors: this build has no grammars.
    #[cfg(not(feature = "treesitter"))]
    #[expect(clippy::unused_self, reason = "the same call as with grammars")]
    const fn block_spans(&self, _: &[DocLine], _: usize, _: &str) -> Vec<FloatSpan> {
        Vec::new()
    }

    /// The colors of the code `block`, whose first line is line `first`.
    #[cfg(feature = "treesitter")]
    fn block_spans(&self, block: &[DocLine], first: usize, language: &str) -> Vec<FloatSpan> {
        let own = self.syntax_map.language(self.active_buffer_id());
        let name = Some(language).filter(|name| !name.is_empty()).or(own);
        let (Some(registry), Some(name)) = (self.syntax_map.registry(), name) else {
            return Vec::new();
        };
        if !registry.available().iter().any(|known| known == name) {
            return Vec::new();
        }
        let Some(mut syntax) = registry.load(name).ok().and_then(|c| Syntax::new(c).ok()) else {
            return Vec::new();
        };
        let text: Vec<&str> = block.iter().map(|doc| doc.text.as_str()).collect();
        let rope = Rope::from_str(&text.join("\n"));
        if syntax.parse(&rope, HIGHLIGHT_BUDGET).is_err() {
            return Vec::new();
        }
        let groups = syntax.groups();
        let mut spans = Vec::new();
        for found in syntax.highlights(&rope, 0..rope.len_bytes(), HIGHLIGHT_BUDGET) {
            let Some(group) = groups.get(found.capture as usize).copied().flatten() else {
                continue;
            };
            // A span over several lines is cut at each of them.
            let mut start = 0;
            for (row, line) in text.iter().enumerate() {
                let end = start + line.len();
                let from = found.start_byte.max(start);
                let to = found.end_byte.min(end);
                if from < to {
                    spans.push(FloatSpan {
                        line: first + row,
                        bytes: from - start..to - start,
                        style: FloatStyle::Syntax(group),
                    });
                }
                start = end + 1;
            }
        }
        spans
    }
}
