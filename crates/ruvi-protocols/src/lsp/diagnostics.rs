//! Diagnostics from `textDocument/publishDiagnostics`, per file and server,
//! in the shape Rue's Neovim shows them (`nvim-spec/lsp.md`):
//! worse severities first (`severity_sort`), underline only for WARN and
//! ERROR, the source shown only when several servers report on the file
//! (`source = 'if_many'`), and `[d` / `]d` jumps.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;

use lsp_types::{Code, DiagnosticSeverity, Message, PublishDiagnosticsParams, Uri};
use ropey::Rope;

use super::encoding::PositionEncoding;
use super::position::range_to_bytes;

pub use ruvi_core::diagnostics::DiagnosticSeverity as Severity;

/// The words of a diagnostic's message, plain or marked up.
#[must_use]
pub fn message_text(message: &Message) -> String {
    match message {
        Message::String(text) => text.clone(),
        Message::MarkupContent(markup) => markup.value.clone(),
    }
}

/// Converts an LSP diagnostic severity to [`Severity`]. A missing or
/// unrecognized severity counts as an error, as the spec says clients should.
#[must_use]
pub fn severity_from_lsp(severity: Option<DiagnosticSeverity>) -> Severity {
    match severity {
        Some(DiagnosticSeverity::Warning) => Severity::Warn,
        Some(DiagnosticSeverity::Information) => Severity::Info,
        Some(DiagnosticSeverity::Hint) => Severity::Hint,
        _ => Severity::Error,
    }
}

/// One diagnostic resolved to byte offsets of the current text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    /// Byte range in the document (may be empty).
    pub range: std::ops::Range<usize>,
    /// 0-based line of `range.start`.
    pub line: u32,
    /// Severity.
    pub severity: Severity,
    /// Message (may span lines).
    pub message: String,
    /// Reporting tool (`rustc`, `clippy`, `Lua Diagnostics.`), if given.
    pub source: Option<String>,
    /// Diagnostic code (`E0308`, `unused_variables`), if given.
    pub code: Option<String>,
    /// Name of the server that published it.
    pub server: String,
}

#[derive(Clone, Debug, Default)]
struct Published {
    version: Option<i32>,
    items: Vec<lsp_types::Diagnostic>,
}

/// Latest diagnostics per document and server.
#[derive(Clone, Debug, Default)]
pub struct DiagnosticStore {
    files: HashMap<Uri, BTreeMap<String, Published>>,
}

impl DiagnosticStore {
    /// Records a `publishDiagnostics` notification from `server`, replacing
    /// what that server said about the file before. An empty list clears it.
    pub fn publish(&mut self, server: &str, params: PublishDiagnosticsParams) {
        let per_server = self.files.entry(params.uri).or_default();
        if params.diagnostics.is_empty() {
            per_server.remove(server);
        } else {
            per_server.insert(
                server.to_owned(),
                Published {
                    version: params.version,
                    items: params.diagnostics,
                },
            );
        }
        self.files.retain(|_, servers| !servers.is_empty());
    }

    /// Forgets everything `server` reported (server stopped or restarted).
    pub fn clear_server(&mut self, server: &str) {
        for servers in self.files.values_mut() {
            servers.remove(server);
        }
        self.files.retain(|_, servers| !servers.is_empty());
    }

    /// Whether anything is recorded for `uri`.
    #[must_use]
    pub fn has(&self, uri: &Uri) -> bool {
        self.files.contains_key(uri)
    }

    /// The diagnostics of `uri` resolved against `text`, sorted by line, then
    /// severity (worst first), then column.
    ///
    /// Diagnostics published for a different document version than
    /// `current_version` are kept (servers often lag a keystroke) but are
    /// clamped to the text, so they can never point outside it.
    #[must_use]
    pub fn resolve(
        &self,
        uri: &Uri,
        text: &Rope,
        encoding_of: impl Fn(&str) -> PositionEncoding,
    ) -> Vec<Diagnostic> {
        let Some(servers) = self.files.get(uri) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for (server, published) in servers {
            let encoding = encoding_of(server);
            for d in &published.items {
                let range = range_to_bytes(text, d.range, encoding);
                let range = range.start..range.end.max(range.start);
                out.push(Diagnostic {
                    line: d.range.start.line,
                    range,
                    severity: severity_from_lsp(d.severity),
                    message: message_text(&d.message),
                    source: d.source.clone(),
                    code: d.code.as_ref().map(|c| match c {
                        Code::Int(n) => n.to_string(),
                        Code::String(s) => s.clone(),
                    }),
                    server: server.clone(),
                });
            }
        }
        out.sort_by(|a, b| {
            (a.line, a.severity, a.range.start).cmp(&(b.line, b.severity, b.range.start))
        });
        out
    }

    /// The document version each server last published for, if it said.
    #[must_use]
    pub fn versions(&self, uri: &Uri) -> Vec<(String, Option<i32>)> {
        self.files.get(uri).map_or_else(Vec::new, |servers| {
            servers
                .iter()
                .map(|(name, p)| (name.clone(), p.version))
                .collect()
        })
    }
}

/// Counts per severity (for the statusline), worst first.
#[must_use]
pub fn counts(diagnostics: &[Diagnostic]) -> [usize; 4] {
    let mut counts = [0; 4];
    for d in diagnostics {
        counts[d.severity as usize] += 1;
    }
    counts
}

/// The worst severity on each line (for signs), sorted by line.
#[must_use]
pub fn worst_per_line(diagnostics: &[Diagnostic]) -> Vec<(u32, Severity)> {
    let mut lines: BTreeMap<u32, Severity> = BTreeMap::new();
    for d in diagnostics {
        lines
            .entry(d.line)
            .and_modify(|s| *s = (*s).min(d.severity))
            .or_insert(d.severity);
    }
    lines.into_iter().collect()
}

/// Lines of the hover float for the diagnostics on `line`, worst first.
/// The source is appended only when more than one source reports there.
#[must_use]
pub fn float_lines(diagnostics: &[Diagnostic], line: u32) -> Vec<String> {
    let here: Vec<&Diagnostic> = diagnostics.iter().filter(|d| d.line == line).collect();
    let mut sources: Vec<&str> = here.iter().filter_map(|d| d.source.as_deref()).collect();
    sources.sort_unstable();
    sources.dedup();
    let show_source = sources.len() > 1;
    here.iter()
        .map(|d| {
            let mut text = d.message.clone();
            if let Some(code) = &d.code {
                let _ = write!(text, " [{code}]");
            }
            match (&d.source, show_source) {
                (Some(source), true) => format!("{source}: {text}"),
                _ => text,
            }
        })
        .collect()
}

/// The diagnostic to jump to with `]d` (`forward`) or `[d` from byte
/// `cursor`, wrapping around the file like Neovim.
#[must_use]
pub fn jump_target(
    diagnostics: &[Diagnostic],
    cursor: usize,
    forward: bool,
) -> Option<&Diagnostic> {
    let mut by_pos: Vec<&Diagnostic> = diagnostics.iter().collect();
    by_pos.sort_by_key(|d| d.range.start);
    if forward {
        by_pos
            .iter()
            .find(|d| d.range.start > cursor)
            .or_else(|| by_pos.first())
            .copied()
    } else {
        by_pos
            .iter()
            .rev()
            .find(|d| d.range.start < cursor)
            .or_else(|| by_pos.last())
            .copied()
    }
}

#[cfg(test)]
mod tests {

    use lsp_types::{Position, Range};

    use super::*;

    fn diag(
        line: u32,
        col: u32,
        len: u32,
        severity: Option<DiagnosticSeverity>,
        msg: &str,
        source: &str,
    ) -> lsp_types::Diagnostic {
        lsp_types::Diagnostic {
            range: Range::new(Position::new(line, col), Position::new(line, col + len)),
            severity,
            message: msg.into(),
            source: Some(source.into()),
            ..lsp_types::Diagnostic::default()
        }
    }

    fn uri() -> Uri {
        Uri::from("file:///p/src/main.rs")
    }

    fn publish(store: &mut DiagnosticStore, server: &str, items: Vec<lsp_types::Diagnostic>) {
        store.publish(
            server,
            PublishDiagnosticsParams {
                uri: uri(),
                diagnostics: items,
                version: Some(3),
            },
        );
    }

    const TEXT: &str = "fn main() {\n    let x = 1;\n    let y = é;\n}\n";

    #[test]
    fn resolves_sorts_and_replaces_per_server() {
        let mut store = DiagnosticStore::default();
        publish(
            &mut store,
            "ra",
            vec![
                diag(2, 12, 1, Some(DiagnosticSeverity::Hint), "hint", "rustc"),
                diag(
                    1,
                    8,
                    1,
                    Some(DiagnosticSeverity::Warning),
                    "unused `x`",
                    "rustc",
                ),
                diag(2, 12, 1, None, "mismatched types", "rustc"),
            ],
        );
        publish(
            &mut store,
            "other",
            vec![diag(
                1,
                4,
                3,
                Some(DiagnosticSeverity::Information),
                "info",
                "clippy",
            )],
        );
        let all = store.resolve(&uri(), &Rope::from_str(TEXT), |_| PositionEncoding::Utf16);
        let order: Vec<(&str, Severity)> = all
            .iter()
            .map(|d| (d.message.as_str(), d.severity))
            .collect();
        assert_eq!(
            order,
            [
                ("unused `x`", Severity::Warn),
                ("info", Severity::Info),
                ("mismatched types", Severity::Error),
                ("hint", Severity::Hint),
            ]
        );
        // UTF-16 col 12 on line 2 is `é`, two bytes.
        let err = &all[2];
        assert_eq!(&TEXT[err.range.clone()], "é");
        assert_eq!(counts(&all), [1, 1, 1, 1]);
        assert_eq!(
            worst_per_line(&all),
            [(1, Severity::Warn), (2, Severity::Error)]
        );
        assert_eq!(store.versions(&uri()).len(), 2);

        // A new publish replaces only that server's list; an empty one clears it.
        publish(&mut store, "ra", vec![]);
        assert_eq!(
            store
                .resolve(&uri(), &Rope::from_str(TEXT), |_| PositionEncoding::Utf16)
                .len(),
            1
        );
        store.clear_server("other");
        assert!(!store.has(&uri()));
    }

    #[test]
    fn stale_ranges_are_clamped_to_the_text() {
        let mut store = DiagnosticStore::default();
        publish(
            &mut store,
            "ra",
            vec![diag(40, 3, 5, None, "gone", "rustc")],
        );
        let all = store.resolve(&uri(), &Rope::from_str("short\n"), |_| {
            PositionEncoding::Utf8
        });
        assert_eq!(all[0].range, 6..6);
    }

    #[test]
    fn float_shows_source_only_if_many_and_underline_only_warn_or_worse() {
        let mut store = DiagnosticStore::default();
        publish(
            &mut store,
            "ra",
            vec![diag(
                1,
                8,
                1,
                Some(DiagnosticSeverity::Warning),
                "unused",
                "rustc",
            )],
        );
        let one = store.resolve(&uri(), &Rope::from_str(TEXT), |_| PositionEncoding::Utf8);
        assert_eq!(float_lines(&one, 1), ["unused"]);
        publish(
            &mut store,
            "other",
            vec![diag(
                1,
                4,
                3,
                Some(DiagnosticSeverity::Error),
                "bad",
                "clippy",
            )],
        );
        let two = store.resolve(&uri(), &Rope::from_str(TEXT), |_| PositionEncoding::Utf8);
        assert_eq!(float_lines(&two, 1), ["clippy: bad", "rustc: unused"]);
        assert!(Severity::Warn.underlined() && Severity::Error.underlined());
        assert!(!Severity::Info.underlined() && !Severity::Hint.underlined());
        assert_eq!(Severity::Warn.sign(), 'W');
    }

    #[test]
    fn jumps_wrap_around() {
        let mut store = DiagnosticStore::default();
        publish(
            &mut store,
            "ra",
            vec![
                diag(1, 8, 1, Some(DiagnosticSeverity::Warning), "a", "rustc"),
                diag(2, 12, 1, None, "b", "rustc"),
            ],
        );
        let all = store.resolve(&uri(), &Rope::from_str(TEXT), |_| PositionEncoding::Utf16);
        let a = all[0].range.start;
        let b = all[1].range.start;
        assert_eq!(jump_target(&all, 0, true).unwrap().message, "a");
        assert_eq!(jump_target(&all, a, true).unwrap().message, "b");
        assert_eq!(
            jump_target(&all, b, true).unwrap().message,
            "a",
            "wraps forward"
        );
        assert_eq!(jump_target(&all, b, false).unwrap().message, "a");
        assert_eq!(
            jump_target(&all, 0, false).unwrap().message,
            "b",
            "wraps backward"
        );
        assert!(jump_target(&[], 0, true).is_none());
    }

    #[test]
    fn severity_from_lsp_maps_all_variants_and_defaults_to_error() {
        assert_eq!(
            severity_from_lsp(Some(DiagnosticSeverity::Error)),
            Severity::Error
        );
        assert_eq!(
            severity_from_lsp(Some(DiagnosticSeverity::Warning)),
            Severity::Warn
        );
        assert_eq!(
            severity_from_lsp(Some(DiagnosticSeverity::Information)),
            Severity::Info
        );
        assert_eq!(
            severity_from_lsp(Some(DiagnosticSeverity::Hint)),
            Severity::Hint
        );
        assert_eq!(severity_from_lsp(None), Severity::Error);
        let unknown: DiagnosticSeverity = serde_json::from_str("99").unwrap();
        assert_eq!(severity_from_lsp(Some(unknown)), Severity::Error);
    }

    #[test]
    fn a_marked_up_message_gives_its_words() {
        let message = Message::MarkupContent(lsp_types::MarkupContent {
            kind: lsp_types::MarkupKind::Markdown,
            value: "`x` is unused".to_owned(),
        });
        assert_eq!(message_text(&message), "`x` is unused");
    }
}
