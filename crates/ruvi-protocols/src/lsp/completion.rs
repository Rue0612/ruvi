//! `textDocument/completion` results: the menu entries and what accepting
//! one does to the document.
//!
//! Matches Rue's blink.cmp setup where it touches data: LSP items keep the
//! server's `sortText` order (fuzzy filtering happens in the UI), and
//! accepting an item applies its `textEdit` (or replaces the word before
//! the cursor), expands snippet syntax to plain text and the places the
//! cursor goes through, and applies `additionalTextEdits` such as auto-imports.

use std::ops::Range;

use lsp_types::{
    CompletionItem, CompletionItemKind, CompletionItemTextEdit, CompletionResponse,
    InsertTextFormat, InsertTextMode, TextEdit,
};

use ropey::Rope;

use super::edits::{ByteEdit, EditError, resolve_edits};
use super::encoding::PositionEncoding;
use super::snippet::{Snippet, SnippetStop};

/// One row of the completion menu.
#[derive(Clone, Debug, PartialEq)]
pub struct CompletionEntry {
    /// Text shown in the menu.
    pub label: String,
    /// Kind, for the icon.
    pub kind: Option<CompletionItemKind>,
    /// Extra info shown next to the label (a type or signature).
    pub detail: Option<String>,
    /// Text the fuzzy matcher filters on.
    pub filter_text: String,
    /// Key the server wants items sorted by.
    pub sort_text: String,
    /// Marked deprecated (drawn struck through).
    pub deprecated: bool,
    /// The original item, for `completionItem/resolve` and accepting.
    pub item: CompletionItem,
}

/// Turns a completion response into menu entries in the server's order.
/// Returns the entries and whether the list is incomplete (ask again as
/// the user keeps typing).
#[expect(deprecated, reason = "servers still send `deprecated` beside `tags`")]
#[must_use]
pub fn entries(response: CompletionResponse) -> (Vec<CompletionEntry>, bool) {
    let (items, incomplete) = match response {
        CompletionResponse::CompletionItemList(items) => (items, false),
        CompletionResponse::CompletionList(list) => (list.items, list.is_incomplete),
    };
    let mut out: Vec<CompletionEntry> = items
        .into_iter()
        .map(|item| {
            let deprecated = item.deprecated.unwrap_or(false)
                || item
                    .tags
                    .as_ref()
                    .is_some_and(|t| t.contains(&lsp_types::CompletionItemTag::Deprecated));
            CompletionEntry {
                label: item.label.clone(),
                kind: item.kind,
                detail: item
                    .label_details
                    .as_ref()
                    .and_then(|d| d.detail.clone().or_else(|| d.description.clone()))
                    .or_else(|| item.detail.clone()),
                filter_text: item
                    .filter_text
                    .clone()
                    .unwrap_or_else(|| item.label.clone()),
                sort_text: item.sort_text.clone().unwrap_or_else(|| item.label.clone()),
                deprecated,
                item,
            }
        })
        .collect();
    out.sort_by(|a, b| {
        a.sort_text
            .cmp(&b.sort_text)
            .then_with(|| a.label.cmp(&b.label))
    });
    (out, incomplete)
}

/// What accepting an entry does: edits of the original text (sorted, not
/// overlapping) and where the cursor goes in the text after applying them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Accept {
    /// Edits to apply, in document order.
    pub edits: Vec<ByteEdit>,
    /// Where the inserted text is, after the edits.
    pub inserted: Range<usize>,
    /// A snippet's stops, as bytes of the text after the edits. Empty for
    /// plain text.
    pub stops: Vec<SnippetStop>,
}

fn is_word_byte(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Computes the edits for accepting `item` with the cursor at byte `cursor`
/// of `text`. `step` is one level of the file's indent.
///
/// # Errors
/// [`EditError`] if the item's edits are invalid or overlap.
pub fn accept(
    item: &CompletionItem,
    text: &Rope,
    cursor: usize,
    step: &str,
    encoding: PositionEncoding,
) -> Result<Accept, EditError> {
    // Clamp to the text, then back to a character boundary.
    let cursor = text.char_to_byte(text.byte_to_char(cursor.min(text.len_bytes())));
    let snippet = item.insert_text_format == Some(InsertTextFormat::Snippet);
    let (range, raw) = match &item.text_edit {
        Some(CompletionItemTextEdit::TextEdit(edit)) => (Some(edit.range), edit.new_text.clone()),
        Some(CompletionItemTextEdit::InsertReplaceEdit(edit)) => {
            (Some(edit.insert), edit.new_text.clone())
        }
        None => (
            None,
            item.insert_text
                .clone()
                .unwrap_or_else(|| item.label.clone()),
        ),
    };
    let mut main_edit = if let Some(range) = range {
        let edit = TextEdit {
            range,
            new_text: raw,
        };
        resolve_edits(text, &[edit], encoding)?.remove(0)
    } else {
        // Replace the word before the cursor.
        let word: usize = text
            .chars_at(text.byte_to_char(cursor))
            .reversed()
            .take_while(|c| is_word_byte(*c))
            .map(char::len_utf8)
            .sum();
        let start = cursor - word;
        ByteEdit {
            range: start..cursor,
            new_text: raw,
        }
    };
    let mut stops = Vec::new();
    if snippet {
        if item.insert_text_mode != Some(InsertTextMode::AsIs) {
            let base = indent_before(text, main_edit.range.start);
            main_edit.new_text = indented(&main_edit.new_text, &base, step);
        }
        let read = Snippet::parse(&main_edit.new_text);
        main_edit.new_text = read.text;
        stops = read.stops;
    }
    let additional = item.additional_text_edits.as_deref().unwrap_or_default();
    let mut edits = resolve_edits(text, additional, encoding)?;
    for e in &edits {
        let overlaps = e.range.start < main_edit.range.end && main_edit.range.start < e.range.end;
        if overlaps {
            return Err(EditError::Overlap { line: 0 });
        }
    }
    // The main edit starts later by what the edits before it added.
    let shift: isize = edits
        .iter()
        .filter(|e| e.range.end <= main_edit.range.start)
        .map(|e| e.new_text.len().cast_signed() - e.range.len().cast_signed())
        .sum();
    let start = main_edit.range.start.saturating_add_signed(shift);
    for stop in &mut stops {
        stop.range = stop.range.start + start..stop.range.end + start;
    }
    let inserted = start..start + main_edit.new_text.len();
    edits.push(main_edit);
    edits.sort_by_key(|e| (e.range.start, e.range.end));
    Ok(Accept {
        edits,
        inserted,
        stops,
    })
}

/// `source` with each line after the first as deep as the line it goes into
/// (`base`), and its own tabs as steps of `step`: what the protocol asks for
/// snippets, whose lines are written as if they started at the margin.
fn indented(source: &str, base: &str, step: &str) -> String {
    let mut lines = source.split('\n');
    let mut out = lines.next().unwrap_or_default().to_owned();
    for line in lines {
        out.push('\n');
        let text = line.trim_start_matches('\t');
        if !text.is_empty() {
            out.push_str(base);
        }
        out.push_str(&step.repeat(line.len() - text.len()));
        out.push_str(text);
    }
    out
}

/// The blanks that start the line of byte `at`, up to `at`.
fn indent_before(text: &Rope, at: usize) -> String {
    let at = text.byte_to_char(at);
    let start = text.line_to_char(text.char_to_line(at));
    let line = text.slice(start..at);
    line.chars()
        .take_while(|c| matches!(c, ' ' | '\t'))
        .collect()
}

#[cfg(test)]
mod tests {
    use lsp_types::{CompletionList, InsertReplaceEdit, Position, Range};

    use super::*;

    fn item(label: &str) -> CompletionItem {
        CompletionItem {
            label: label.into(),
            ..CompletionItem::default()
        }
    }

    fn apply(text: &str, accept: &Accept) -> String {
        let mut out = text.to_owned();
        for e in accept.edits.iter().rev() {
            out.replace_range(e.range.clone(), &e.new_text);
        }
        out
    }

    #[test]
    fn entries_follow_sort_text_and_report_incomplete() {
        let mut b = item("beta");
        b.sort_text = Some("0".into());
        b.detail = Some("fn beta()".into());
        let mut a = item("alpha");
        a.tags = Some(vec![lsp_types::CompletionItemTag::Deprecated]);
        let (list, incomplete) = entries(CompletionResponse::CompletionList(CompletionList {
            item_defaults: None,
            apply_kind: None,
            is_incomplete: true,
            items: vec![a, b],
        }));
        assert!(incomplete);
        assert_eq!(list[0].label, "beta");
        assert_eq!(list[0].detail.as_deref(), Some("fn beta()"));
        assert!(list[1].deprecated);
        assert_eq!(list[1].filter_text, "alpha");
        let (list, incomplete) = entries(CompletionResponse::CompletionItemList(vec![item("x")]));
        assert!(!incomplete && list.len() == 1);
    }

    #[test]
    fn plain_items_replace_the_word_before_the_cursor() {
        let text = "let v = vec.pu";
        let accepted = accept(
            &item("push"),
            &Rope::from_str(text),
            text.len(),
            "",
            PositionEncoding::Utf16,
        )
        .unwrap();
        assert_eq!(apply(text, &accepted), "let v = vec.push");
        assert_eq!(accepted.inserted.end, "let v = vec.push".len());

        let text = "ação.";
        let accepted = accept(
            &item("len"),
            &Rope::from_str(text),
            text.len(),
            "",
            PositionEncoding::Utf16,
        )
        .unwrap();
        assert_eq!(apply(text, &accepted), "ação.len");
    }

    #[test]
    fn text_edits_snippets_and_auto_imports() {
        // rust-analyzer: `HashMap` with an auto-import and a snippet edit.
        let text = "fn main() {\n    let m = Hash\n}\n";
        let mut it = item("HashMap");
        it.insert_text_format = Some(InsertTextFormat::Snippet);
        it.text_edit = Some(CompletionItemTextEdit::TextEdit(TextEdit {
            range: Range::new(Position::new(1, 12), Position::new(1, 16)),
            new_text: "HashMap::new($1)$0".into(),
        }));
        it.additional_text_edits = Some(vec![TextEdit {
            range: Range::new(Position::new(0, 0), Position::new(0, 0)),
            new_text: "use std::collections::HashMap;\n\n".into(),
        }]);
        let accepted = accept(&it, &Rope::from_str(text), 28, "", PositionEncoding::Utf8).unwrap();
        let after = apply(text, &accepted);
        assert_eq!(
            after,
            "use std::collections::HashMap;\n\nfn main() {\n    let m = HashMap::new()\n}\n"
        );
        assert_eq!(
            &after[..accepted.stops[0].range.start],
            "use std::collections::HashMap;\n\nfn main() {\n    let m = HashMap::new("
        );

        // insert/replace edits use the insert range.
        let text = "foo.barbaz";
        let mut it = item("bar_x");
        it.text_edit = Some(CompletionItemTextEdit::InsertReplaceEdit(
            InsertReplaceEdit {
                new_text: "bar_x".into(),
                insert: Range::new(Position::new(0, 4), Position::new(0, 7)),
                replace: Range::new(Position::new(0, 4), Position::new(0, 10)),
            },
        ));
        let accepted = accept(&it, &Rope::from_str(text), 7, "", PositionEncoding::Utf16).unwrap();
        assert_eq!(apply(text, &accepted), "foo.bar_xbaz");
    }

    #[test]
    fn a_snippet_takes_the_indent_of_its_line_and_of_the_file() {
        // Why: servers write a snippet's lines from the margin, with tabs.
        let text = "fn main() {\n    fo\n}\n";
        let mut it = item("for");
        it.insert_text_format = Some(InsertTextFormat::Snippet);
        it.insert_text = Some("for ${1:i} in $2 {\n\t$0\n\n}".into());
        let rope = Rope::from_str(text);
        let accepted = accept(&it, &rope, 18, "    ", PositionEncoding::Utf8).unwrap();
        let after = apply(text, &accepted);
        assert_eq!(
            after,
            "fn main() {\n    for i in  {\n        \n\n    }\n}\n"
        );
        let stops = accepted.stops.iter();
        let stops: Vec<_> = stops.map(|s| (s.number, s.range.clone())).collect();
        assert_eq!(stops, [(1, 20..21), (2, 25..25), (0, 36..36)]);

        it.insert_text_mode = Some(InsertTextMode::AsIs);
        let accepted = accept(&it, &rope, 18, "    ", PositionEncoding::Utf8).unwrap();
        assert!(apply(text, &accepted).contains("{\n\t\n\n}\n"));
    }
}
