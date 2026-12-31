//! Text objects in Visual mode: they select, or grow what is selected.

use ruvi_core::buffer::Buffer;
use ruvi_core::coords::CharIdx;
use ruvi_core::editor::EditorState;

use crate::motions::{
    LineGraphemes, RangeShape, char_idx_to_row_char_col, line_content_char_len, resolve_text_object,
};
use crate::prose::{paragraph_after, paragraph_before};
use crate::sentences::{Sentences, select_sentences};
use crate::words::{words_after, words_before};
use crate::{ModalEngine, Mode, TextObjectKind, TextObjectSpec, VisualKind};

/// What a text object leaves selected.
struct Selection {
    anchor: CharIdx,
    cursor: CharIdx,
    /// `None` keeps the kind of Visual mode.
    shape: Option<RangeShape>,
}

/// The letter at `col`, the last one past the line's end, or the start of an
/// empty line.
fn letter_at(buf: &Buffer, row: usize, col: usize) -> CharIdx {
    let letters = LineGraphemes::for_line(buf, row);
    let line_start = buf.rope().line_to_char(row);
    if letters.is_empty() {
        return CharIdx(line_start);
    }
    let letter = letters
        .char_col_to_grapheme(col)
        .min(letters.max_normal_grapheme());
    CharIdx(line_start + letters.grapheme_char_start(letter))
}

/// The last letter of the text that ends before `end`.
fn letter_before(buf: &Buffer, end: CharIdx) -> CharIdx {
    let (row, col) = char_idx_to_row_char_col(buf, CharIdx(end.0.saturating_sub(1)));
    letter_at(buf, row, col)
}

fn last_letter(buf: &Buffer, row: usize) -> CharIdx {
    letter_at(buf, row, line_content_char_len(buf, row))
}

impl ModalEngine {
    pub(crate) fn select_visual_text_object(
        &mut self,
        spec: TextObjectSpec,
        count: usize,
        editor: &mut EditorState,
    ) {
        if let TextObjectKind::Ai { id, search } = spec.kind {
            self.select_visual_ai_object(id, spec.inner, search, count, editor);
            return;
        }
        let Some(selection) = self.selection_of(spec, count.max(1), editor) else {
            return;
        };
        if let Some(ref mut vis) = self.visual {
            vis.anchor = selection.anchor;
            vis.block_want_eol = false;
            // As in Vim, `ip` in `v` selects lines, and `iw` in `V` letters.
            vis.kind = match (selection.shape, vis.kind) {
                (Some(RangeShape::Linewise), _) => VisualKind::Line,
                (Some(RangeShape::Charwise), VisualKind::Line) => VisualKind::Char,
                (_, kind) => kind,
            };
            if spec.kind == TextObjectKind::Sentence {
                vis.kind = VisualKind::Char;
            }
            self.mode = Mode::Visual(vis.kind);
        }
        editor.set_cursor(selection.cursor);
    }

    fn selection_of(
        &self,
        spec: TextObjectSpec,
        count: usize,
        editor: &EditorState,
    ) -> Option<Selection> {
        let buf = editor.active_buffer();
        let vis = self.visual.as_ref()?;
        let (anchor, cursor) = (vis.anchor, editor.cursor());
        let object = || {
            let n_lines = self.ai_n_lines();
            let range = resolve_text_object(spec, count, n_lines, buf, cursor)?;
            Some(match range.shape {
                RangeShape::Linewise => Selection {
                    anchor: CharIdx(buf.rope().line_to_char(range.start_row)),
                    cursor: if spec.kind == TextObjectKind::Paragraph {
                        CharIdx(buf.rope().line_to_char(range.end_row))
                    } else {
                        last_letter(buf, range.end_row)
                    },
                    shape: Some(RangeShape::Linewise),
                },
                RangeShape::Charwise => Selection {
                    anchor: range.start,
                    cursor: letter_before(buf, range.end).max(range.start),
                    shape: Some(RangeShape::Charwise),
                },
            })
        };
        let grown = |cursor, shape| Selection {
            anchor,
            cursor,
            shape,
        };
        let big = spec.kind == TextObjectKind::BigWord;
        match spec.kind {
            TextObjectKind::Word | TextObjectKind::BigWord if cursor > anchor => {
                let end = words_after(buf, cursor, count, spec.inner, big)?;
                Some(grown(letter_before(buf, end), Some(RangeShape::Charwise)))
            }
            TextObjectKind::Word | TextObjectKind::BigWord if cursor < anchor => {
                let start = words_before(buf, cursor, count, spec.inner, big)?;
                Some(grown(start, Some(RangeShape::Charwise)))
            }
            TextObjectKind::Sentence => {
                let shape = Some(RangeShape::Charwise);
                Some(
                    match select_sentences(spec.inner, count, buf, (anchor, cursor)) {
                        Sentences::New(anchor, cursor) => Selection {
                            anchor,
                            cursor,
                            shape,
                        },
                        Sentences::Grown(cursor) => grown(cursor, shape),
                    },
                )
            }
            TextObjectKind::Paragraph => {
                let object = object()?;
                let row_of = |at| char_idx_to_row_char_col(buf, at).0;
                let (from, to) = (row_of(anchor), row_of(cursor));
                let selected = vis.kind == VisualKind::Line
                    && (row_of(object.anchor), row_of(object.cursor)) == (from, to);
                let row = if to < from {
                    paragraph_before(buf, to, count, spec.inner)?
                } else if to > from || selected {
                    paragraph_after(buf, to, count, spec.inner)?
                } else {
                    return Some(object);
                };
                Some(grown(CharIdx(buf.rope().line_to_char(row)), None))
            }
            _ => object(),
        }
    }
}
