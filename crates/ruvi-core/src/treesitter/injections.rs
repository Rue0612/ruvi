//! The `injections.scm` query of a grammar: which parts of a file are written
//! in another language (decision 0148).

use std::ops::Range;
use std::sync::OnceLock;
use std::time::Instant;

use ropey::Rope;
use tree_sitter::{Language, Node, Query, Range as TextRange, Tree};

use super::captures::captures_within;
use super::language::LanguageConfig;
use super::queries::{lua_match_as_match, optional_query};

const CONTENT: &str = "injection.content";
const LANGUAGE: &str = "injection.language";
const INCLUDE_CHILDREN: &str = "injection.include-children";

/// The longest language name that is read from a file's text.
const MAX_NAME_BYTES: usize = 64;

/// Patterns that Ruvi adds after a grammar's own `injections.scm`, by the
/// grammar's repository and name.
const ADDITIONS: [(&str, &str, &str); 1] = [(
    "https://github.com/tree-sitter-grammars/tree-sitter-markdown",
    "markdown",
    include_str!("additions/markdown_injections.scm"),
)];

/// Ruvi's own injections for the grammar `name` of the repository `url`.
pub(super) fn additions_for(url: &str, name: &str) -> &'static str {
    ADDITIONS
        .iter()
        .find_map(|&(of, grammar, text)| (of == url && grammar == name).then_some(text))
        .unwrap_or_default()
}

/// `injections.scm` as read, and its query once something asked for it.
#[derive(Debug, Default)]
pub(super) struct Injections {
    source: String,
    query: OnceLock<Option<InjectionQuery>>,
}

/// A compiled `injections.scm`.
#[derive(Debug)]
struct InjectionQuery {
    query: Query,
    content: u32,
    /// The capture whose text names the language.
    language: Option<u32>,
    patterns: Vec<Pattern>,
}

/// What a pattern sets with `#set!`.
#[derive(Debug)]
struct Pattern {
    language: Option<String>,
    include_children: bool,
}

/// A part of a file in another language.
#[derive(Debug)]
pub(super) struct Injected {
    /// The language as the file or the query writes it.
    pub(super) language: String,
    /// The bytes from the first to the last one of `ranges`.
    pub(super) bytes: Range<usize>,
    /// Its text, without what belongs to the language around it, such as the
    /// `>` of each line of a quote. Never empty.
    pub(super) ranges: Vec<TextRange>,
}

impl LanguageConfig {
    /// Adds an `injections.scm` query. Like the indents, it is compiled on
    /// first use, and ignored when it doesn't compile.
    #[must_use]
    pub fn with_injections(mut self, injections: &str) -> Self {
        self.injections = Injections {
            source: lua_match_as_match(injections),
            query: OnceLock::new(),
        };
        self
    }

    fn injections(&self) -> Option<&InjectionQuery> {
        self.injections
            .query
            .get_or_init(|| {
                InjectionQuery::new(self.language(), self.name(), &self.injections.source)
            })
            .as_ref()
    }

    /// The parts of `bytes` in another language, in order and apart from each
    /// other, and the byte up to which they are all found: less than the end
    /// of `bytes` when `deadline` came first.
    ///
    /// `inside` is the text of this language, when it is a part of a file
    /// itself.
    pub(super) fn injected(
        &self,
        (tree, rope): (&Tree, &Rope),
        bytes: Range<usize>,
        inside: Option<&[TextRange]>,
        deadline: Instant,
    ) -> (Vec<Injected>, usize) {
        let mut found: Vec<Injected> = Vec::new();
        let Some(injections) = self.injections() else {
            return (found, bytes.end);
        };
        let query = &injections.query;
        let reached = captures_within(query, (tree, rope), bytes, deadline, |found_by, capture| {
            if capture.index != injections.content {
                return;
            }
            let Some(pattern) = injections.patterns.get(found_by.pattern_index) else {
                return;
            };
            let named = || {
                let language = injections.language?;
                let mut names = found_by.captures().iter().filter(|c| c.index == language);
                name_in(rope, names.next()?.node)
            };
            let Some(language) = pattern.language.clone().or_else(named) else {
                return;
            };
            let ranges = text_of(capture.node, pattern.include_children, inside);
            let (Some(first), Some(last)) = (ranges.first(), ranges.last()) else {
                return;
            };
            let bytes = first.start_byte..last.end_byte;
            if found
                .last()
                .is_none_or(|before| before.bytes.end <= bytes.start)
            {
                found.push(Injected {
                    language,
                    bytes,
                    ranges,
                });
            }
        });
        (found, reached)
    }
}

impl InjectionQuery {
    fn new(language: &Language, name: &str, source: &str) -> Option<Self> {
        let mut query = optional_query(language, name, "injections.scm", source)?;
        let content = query.capture_index_for_name(CONTENT)?;
        let patterns: Vec<Pattern> = (0..query.pattern_count())
            .map(|pattern| Pattern::new(&query, pattern))
            .collect();
        // Rust reads the inside of a macro as Rust again. The grammar already
        // colors it, and a part of a macro is rarely whole code.
        for (index, pattern) in patterns.iter().enumerate() {
            if pattern.language.as_deref() == Some(name) {
                query.disable_pattern(index);
            }
        }
        Some(Self {
            language: query.capture_index_for_name(LANGUAGE),
            query,
            content,
            patterns,
        })
    }
}

impl Pattern {
    fn new(query: &Query, pattern: usize) -> Self {
        let settings = query.property_settings(pattern);
        let set = |key: &str| settings.iter().find(|setting| setting.key.as_ref() == key);
        Self {
            language: set(LANGUAGE).and_then(|setting| setting.value.as_deref().map(str::to_owned)),
            include_children: set(INCLUDE_CHILDREN).is_some(),
        }
    }
}

/// The language that `node` names: its first word, as in `rust,ignore`.
fn name_in(rope: &Rope, node: Node<'_>) -> Option<String> {
    if node.byte_range().len() > MAX_NAME_BYTES {
        return None;
    }
    let text = rope.get_byte_slice(node.byte_range())?.to_string();
    let in_name = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '+' | '#');
    let name = text.split(|c| !in_name(c)).next()?;
    (!name.is_empty()).then(|| name.to_ascii_lowercase())
}

/// The ranges of `node` without its named children, unless they are included, and
/// only what is `inside` them.
fn text_of(node: Node<'_>, include_children: bool, inside: Option<&[TextRange]>) -> Vec<TextRange> {
    let mut ranges = Vec::new();
    let mut rest = node.range();
    if !include_children {
        for child in node.named_children(&mut node.walk()) {
            let child = child.range();
            // Markdown marks each line of a code block with an empty node.
            if child.start_byte == child.end_byte {
                continue;
            }
            if child.start_byte > rest.start_byte {
                ranges.push(TextRange {
                    end_byte: child.start_byte,
                    end_point: child.start_point,
                    ..rest
                });
            }
            rest.start_byte = child.end_byte;
            rest.start_point = child.end_point;
        }
    }
    if rest.start_byte < rest.end_byte {
        ranges.push(rest);
    }
    let Some(inside) = inside else {
        return ranges;
    };
    ranges
        .iter()
        .flat_map(|range| inside.iter().filter_map(|outer| common(range, outer)))
        .collect()
}

/// The part that `a` and `b` share.
fn common(a: &TextRange, b: &TextRange) -> Option<TextRange> {
    let from = if a.start_byte >= b.start_byte { a } else { b };
    let to = if a.end_byte <= b.end_byte { a } else { b };
    (from.start_byte < to.end_byte).then_some(TextRange {
        start_byte: from.start_byte,
        start_point: from.start_point,
        end_byte: to.end_byte,
        end_point: to.end_point,
    })
}
