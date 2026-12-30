//! What a file defines (`textDocument/documentSymbol`): the `gO` list.

use lsp_types::{DocumentSymbol, DocumentSymbolResponse, Position, SymbolKind};
use ropey::Rope;

use super::PositionEncoding;
use super::position::position_to_byte;

/// Most symbols one file gives.
pub const MAX_SYMBOLS: usize = 10_000;

/// Longest name or detail kept, in characters.
const MAX_TEXT_CHARS: usize = 200;

/// One thing a file defines.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Symbol {
    /// Its name, one line without control characters.
    pub name: String,
    /// More about it, such as a function's signature. May be empty.
    pub detail: String,
    /// What it is, in a word. Empty when the server's kind has no name here.
    pub kind: &'static str,
    /// What holds it, such as a type. May be empty.
    pub container: String,
    /// How many symbols it is inside of.
    pub depth: usize,
    /// 0-based row of the name.
    pub row: usize,
    /// 0-based byte column of the name.
    pub col: usize,
}

/// The symbols of an answer about `text`, in the order of the file.
pub(super) fn symbols(
    answer: DocumentSymbolResponse,
    text: &Rope,
    encoding: PositionEncoding,
) -> Vec<Symbol> {
    let mut out = Vec::new();
    match answer {
        DocumentSymbolResponse::DocumentSymbolList(tree) => {
            let reader = Reader { text, encoding };
            reader.add_tree(tree, "", 0, &mut out);
        }
        DocumentSymbolResponse::SymbolInformationList(flat) => {
            let reader = Reader { text, encoding };
            for found in flat.into_iter().take(MAX_SYMBOLS) {
                let base = found.base_symbol_information;
                let start = found.location.range.start;
                let container = base.container_name.unwrap_or_default();
                out.extend(
                    reader
                        .symbol(&base.name, base.kind, start)
                        .map(|symbol| Symbol {
                            container: one_line(&container),
                            ..symbol
                        }),
                );
            }
            out.sort_by_key(|symbol| (symbol.row, symbol.col));
        }
    }
    out
}

/// Turns the server's places into places in `text`.
pub(super) struct Reader<'a> {
    pub(super) text: &'a Rope,
    pub(super) encoding: PositionEncoding,
}

impl Reader<'_> {
    /// Adds `tree` and what is inside each symbol. It is only as deep as the
    /// JSON parser allows.
    fn add_tree(
        &self,
        tree: Vec<DocumentSymbol>,
        container: &str,
        depth: usize,
        out: &mut Vec<Symbol>,
    ) {
        for found in tree {
            if out.len() >= MAX_SYMBOLS {
                return;
            }
            let start = found.selection_range.start;
            let Some(symbol) = self.symbol(&found.name, found.kind, start) else {
                continue;
            };
            let name = symbol.name.clone();
            out.push(Symbol {
                detail: one_line(&found.detail.unwrap_or_default()),
                container: container.to_owned(),
                depth,
                ..symbol
            });
            let inside = found.children.unwrap_or_default();
            self.add_tree(inside, &name, depth + 1, out);
        }
    }

    /// `None` when it has no name to show.
    pub(super) fn symbol(&self, name: &str, kind: SymbolKind, start: Position) -> Option<Symbol> {
        let name = one_line(name);
        if name.is_empty() {
            return None;
        }
        let byte = position_to_byte(self.text, start, self.encoding);
        let row = self.text.byte_to_line(byte);
        Some(Symbol {
            name,
            detail: String::new(),
            kind: kind_name(kind),
            container: String::new(),
            depth: 0,
            row,
            col: byte - self.text.line_to_byte(row),
        })
    }
}

pub(super) fn one_line(text: &str) -> String {
    let shown = text.trim().chars().filter(|c| !c.is_control());
    shown.take(MAX_TEXT_CHARS).collect()
}

const fn kind_name(kind: SymbolKind) -> &'static str {
    match kind {
        SymbolKind::File => "file",
        SymbolKind::Module => "module",
        SymbolKind::Namespace => "namespace",
        SymbolKind::Package => "package",
        SymbolKind::Class => "class",
        SymbolKind::Method => "method",
        SymbolKind::Property => "property",
        SymbolKind::Field => "field",
        SymbolKind::Constructor => "constructor",
        SymbolKind::Enum => "enum",
        SymbolKind::Interface => "interface",
        SymbolKind::Function => "function",
        SymbolKind::Variable => "variable",
        SymbolKind::Constant => "constant",
        SymbolKind::String => "string",
        SymbolKind::Number => "number",
        SymbolKind::Boolean => "boolean",
        SymbolKind::Array => "array",
        SymbolKind::Object => "object",
        SymbolKind::Key => "key",
        SymbolKind::Null => "null",
        SymbolKind::EnumMember => "enum member",
        SymbolKind::Struct => "struct",
        SymbolKind::Event => "event",
        SymbolKind::Operator => "operator",
        SymbolKind::TypeParameter => "type parameter",
        SymbolKind::Custom(_) => "",
    }
}

#[cfg(test)]
#[path = "symbols_tests.rs"]
mod tests;
