//! `textDocument/completion` results: the menu entries and what accepting
//! one does to the document.
//!
//! Matches Rue's blink.cmp setup where it touches data: LSP items keep the
//! server's `sortText` order (fuzzy filtering happens in the UI), and
//! accepting an item applies its `textEdit` (or replaces the word before
//! the cursor), expands snippet syntax to plain text with the cursor on the
//! first tabstop, and applies `additionalTextEdits` such as auto-imports.

use lsp_types::{
    CompletionItem, CompletionItemKind, CompletionItemTextEdit, CompletionResponse,
    InsertTextFormat, TextEdit,
};

use ropey::Rope;

use super::edits::{ByteEdit, EditError, resolve_edits};
use super::encoding::PositionEncoding;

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
/// overlapping) and the cursor byte offset in the text after applying them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Accept {
    /// Edits to apply, in document order.
    pub edits: Vec<ByteEdit>,
    /// Cursor position after the edits.
    pub cursor: usize,
}

fn is_word_byte(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Computes the edits for accepting `item` with the cursor at byte `cursor`
/// of `text`.
///
/// # Errors
/// [`EditError`] if the item's edits are invalid or overlap.
pub fn accept(
    item: &CompletionItem,
    text: &Rope,
    cursor: usize,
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
    let (new_text, tabstop) = if snippet {
        expand_snippet(&raw)
    } else {
        let len = raw.len();
        (raw, len)
    };

    let main_edit = if let Some(range) = range {
        resolve_edits(text, &[TextEdit { range, new_text }], encoding)?.remove(0)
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
            new_text,
        }
    };
    let additional = item.additional_text_edits.as_deref().unwrap_or_default();
    let mut edits = resolve_edits(text, additional, encoding)?;
    for e in &edits {
        let overlaps = e.range.start < main_edit.range.end && main_edit.range.start < e.range.end;
        if overlaps {
            return Err(EditError::Overlap { line: 0 });
        }
    }
    // Cursor: inside the main edit, shifted by edits before it.
    let shift: isize = edits
        .iter()
        .filter(|e| e.range.end <= main_edit.range.start)
        .map(|e| e.new_text.len().cast_signed() - e.range.len().cast_signed())
        .sum();
    let cursor = (main_edit.range.start.cast_signed() + shift).cast_unsigned() + tabstop;
    edits.push(main_edit);
    edits.sort_by_key(|e| (e.range.start, e.range.end));
    Ok(Accept { edits, cursor })
}

/// Expands LSP snippet syntax to plain text. Returns the text and the byte
/// offset of the first tabstop (`$1`, else `$0`, else the end).
///
/// Placeholders keep their default text (`${1:name}` → `name`), choices
/// their first option, variables their default or nothing. Full tabstop
/// navigation comes with snippet support (T4.2b).
#[must_use]
pub fn expand_snippet(snippet: &str) -> (String, usize) {
    let mut out = String::with_capacity(snippet.len());
    let mut stops: Vec<(u32, usize)> = Vec::new();
    expand_into(snippet, &mut out, &mut stops);
    let first = stops
        .iter()
        .filter(|(n, _)| *n > 0)
        .min_by_key(|(n, _)| *n)
        .or_else(|| stops.iter().find(|(n, _)| *n == 0))
        .map_or(out.len(), |(_, at)| *at);
    (out, first)
}

fn expand_into(s: &str, out: &mut String, stops: &mut Vec<(u32, usize)>) {
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\\' && i + 1 < chars.len() && matches!(chars[i + 1], '$' | '}' | '\\' | ',' | '|')
        {
            out.push(chars[i + 1]);
            i += 2;
            continue;
        }
        if c != '$' {
            out.push(c);
            i += 1;
            continue;
        }
        // `$1`, `$name`
        if i + 1 < chars.len() && (chars[i + 1].is_ascii_alphanumeric() || chars[i + 1] == '_') {
            let start = i + 1;
            let mut j = start;
            while j < chars.len() && (chars[j].is_ascii_alphanumeric() || chars[j] == '_') {
                j += 1;
            }
            let name: String = chars[start..j].iter().collect();
            if let Ok(n) = name.parse::<u32>() {
                stops.push((n, out.len()));
            }
            i = j;
            continue;
        }
        // `${...}`
        if i + 1 < chars.len() && chars[i + 1] == '{' {
            let Some(close) = matching_brace(&chars, i + 1) else {
                out.push(c);
                i += 1;
                continue;
            };
            let inner: String = chars[i + 2..close].iter().collect();
            let name_end = inner
                .find(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_'))
                .unwrap_or(inner.len());
            let (name, rest) = inner.split_at(name_end);
            if let Ok(n) = name.parse::<u32>() {
                stops.push((n, out.len()));
            }
            if let Some(default) = rest.strip_prefix(':') {
                expand_into(default, out, stops);
            } else if let Some(choices) = rest.strip_prefix('|').and_then(|r| r.strip_suffix('|')) {
                let first = choices.split(',').next().unwrap_or("");
                out.push_str(first);
            }
            i = close + 1;
            continue;
        }
        out.push(c);
        i += 1;
    }
}

fn matching_brace(chars: &[char], open: usize) -> Option<usize> {
    let mut depth = 0usize;
    let mut i = open;
    while i < chars.len() {
        match chars[i] {
            '\\' => i += 1,
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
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
            PositionEncoding::Utf16,
        )
        .unwrap();
        assert_eq!(apply(text, &accepted), "let v = vec.push");
        assert_eq!(accepted.cursor, "let v = vec.push".len());

        let text = "ação.";
        let accepted = accept(
            &item("len"),
            &Rope::from_str(text),
            text.len(),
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
        let accepted = accept(&it, &Rope::from_str(text), 28, PositionEncoding::Utf8).unwrap();
        let after = apply(text, &accepted);
        assert_eq!(
            after,
            "use std::collections::HashMap;\n\nfn main() {\n    let m = HashMap::new()\n}\n"
        );
        assert_eq!(
            &after[..accepted.cursor],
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
        let accepted = accept(&it, &Rope::from_str(text), 7, PositionEncoding::Utf16).unwrap();
        assert_eq!(apply(text, &accepted), "foo.bar_xbaz");
    }

    #[test]
    fn snippets_expand_to_plain_text() {
        assert_eq!(
            expand_snippet("println!(\"$1\")$0"),
            ("println!(\"\")".into(), 10)
        );
        assert_eq!(
            expand_snippet("for ${1:i} in ${2:iter} {\n\t$0\n}"),
            ("for i in iter {\n\t\n}".into(), 4)
        );
        assert_eq!(
            expand_snippet("${1|pub,pub(crate)|} fn"),
            ("pub fn".into(), 0)
        );
        assert_eq!(
            expand_snippet("a \\$1 \\} ${TM_FILENAME:x}"),
            ("a $1 } x".into(), 8)
        );
        assert_eq!(
            expand_snippet("${1:outer ${2:inner}}"),
            ("outer inner".into(), 0)
        );
        assert_eq!(expand_snippet("plain"), ("plain".into(), 5));
        assert_eq!(expand_snippet("${unclosed"), ("${unclosed".into(), 10));
    }
}
