//! Incremental parsing with a time budget and viewport-bounded highlighting.

use std::ops::Range;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ropey::Rope;
use tree_sitter::{
    Node, ParseOptions, Parser, QueryCursor, QueryCursorOptions, StreamingIterator, Tree,
};

use super::language::{LanguageConfig, LanguageId};
use crate::tx::InputEdit;

/// Errors raised while setting up or running a parse.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SyntaxError {
    /// The grammar's cargo feature is disabled in this build.
    #[error("tree-sitter grammar `{0}` is not compiled into this build")]
    Unavailable(&'static str),
    /// A vendored query failed to compile (a bug in the bundled `.scm` files).
    #[error("invalid tree-sitter query for `{lang}`: {message}")]
    Query {
        /// Language whose query failed.
        lang: &'static str,
        /// Tree-sitter's error message.
        message: String,
    },
    /// The grammar's ABI is incompatible with the linked Tree-sitter runtime.
    #[error("incompatible tree-sitter grammar `{0}`")]
    IncompatibleGrammar(&'static str),
    /// The parse ran out of its time budget and was paused.
    ///
    /// The previous (edited) tree is kept so highlighting stays approximately
    /// correct; calling [`Syntax::parse`] again with the same text resumes.
    #[error("tree-sitter parse exceeded its time budget")]
    Timeout,
}

/// One highlighted byte range, resolved so that ranges never overlap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HighlightSpan {
    /// First byte of the span.
    pub start_byte: usize,
    /// One past the last byte of the span.
    pub end_byte: usize,
    /// Capture index; resolve it with [`Syntax::capture_name`].
    pub capture: u32,
}

/// The syntax tree of one buffer, kept up to date incrementally.
pub struct Syntax {
    config: Arc<LanguageConfig>,
    parser: Parser,
    tree: Option<Tree>,
    /// A budgeted parse was paused and can be resumed with unchanged text.
    paused: bool,
}

impl std::fmt::Debug for Syntax {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Syntax")
            .field("language", &self.config.id())
            .field("has_tree", &self.tree.is_some())
            .field("paused", &self.paused)
            .finish_non_exhaustive()
    }
}

impl Syntax {
    /// Creates an empty syntax state for `lang`. Call [`Syntax::parse`] next.
    ///
    /// # Errors
    /// Fails when the grammar is not compiled in or its queries are invalid.
    pub fn new(lang: LanguageId) -> Result<Self, SyntaxError> {
        let config = lang
            .config()
            .map_err(|err| SyntaxError::Query {
                lang: lang.name(),
                message: err.to_string(),
            })?
            .ok_or(SyntaxError::Unavailable(lang.name()))?;
        let mut parser = Parser::new();
        parser
            .set_language(config.language())
            .map_err(|_| SyntaxError::IncompatibleGrammar(lang.name()))?;
        Ok(Self {
            config,
            parser,
            tree: None,
            paused: false,
        })
    }

    /// The language being parsed.
    #[must_use]
    pub fn language(&self) -> LanguageId {
        self.config.id()
    }

    /// The current tree, if a parse has completed.
    #[must_use]
    pub const fn tree(&self) -> Option<&Tree> {
        self.tree.as_ref()
    }

    /// Name of a highlight capture (for example `keyword` or `function.method`).
    #[must_use]
    pub fn capture_name(&self, capture: u32) -> &str {
        self.config
            .highlights()
            .capture_names()
            .get(capture as usize)
            .copied()
            .unwrap_or("")
    }

    /// Returns `true` while a budgeted parse is paused and the tree is stale.
    #[must_use]
    pub const fn is_paused(&self) -> bool {
        self.paused
    }

    /// Drops the tree and any paused parse, forcing a full parse next time
    /// (for example after the buffer was reloaded from disk).
    pub fn invalidate(&mut self) {
        self.parser.reset();
        self.paused = false;
        self.tree = None;
    }

    /// Applies buffer edits to the current tree so the next parse is incremental.
    ///
    /// Pass the [`InputEdit`] deltas returned by `Buffer::commit` (and undo/redo) in order.
    /// A paused parse cannot resume over changed text, so it is discarded.
    pub fn edit(&mut self, edits: &[InputEdit]) {
        if edits.is_empty() {
            return;
        }
        if self.paused {
            self.parser.reset();
            self.paused = false;
        }
        if let Some(tree) = self.tree.as_mut() {
            for edit in edits {
                tree.edit(&(*edit).into());
            }
        }
    }

    /// Re-parses `rope`, reusing the previous tree, and pauses after `budget`.
    ///
    /// Large files can be parsed across several frames: when the budget runs
    /// out the parse is paused, and the next call resumes it as long as the
    /// text is unchanged (any [`Syntax::edit`] discards the paused work).
    ///
    /// # Errors
    /// Returns [`SyntaxError::Timeout`] when the budget runs out; the old tree is kept.
    pub fn parse(&mut self, rope: &Rope, budget: Duration) -> Result<(), SyntaxError> {
        let len = rope.len_bytes();
        let mut read = |byte: usize, _point: tree_sitter::Point| -> &[u8] {
            if byte >= len {
                return &[];
            }
            let (chunk, chunk_start, _, _) = rope.chunk_at_byte(byte);
            &chunk.as_bytes()[byte - chunk_start..]
        };
        let start = Instant::now();
        let mut timed_out = |_: &tree_sitter::ParseState| start.elapsed() > budget;
        let options = ParseOptions::new().progress_callback(&mut timed_out);
        let parsed = self
            .parser
            .parse_with_options(&mut read, self.tree.as_ref(), Some(options));
        if let Some(tree) = parsed {
            self.tree = Some(tree);
            self.paused = false;
            Ok(())
        } else {
            self.paused = true;
            Err(SyntaxError::Timeout)
        }
    }

    /// Returns non-overlapping highlight spans intersecting `range` (byte offsets).
    ///
    /// Only the given range is queried, so callers should pass the visible
    /// viewport. When captures overlap, the innermost node wins; for the same
    /// node, the earliest pattern in `highlights.scm` wins. Querying stops
    /// after `budget`, returning whatever was collected.
    #[must_use]
    pub fn highlights(
        &self,
        rope: &Rope,
        range: Range<usize>,
        budget: Duration,
    ) -> Vec<HighlightSpan> {
        let Some(tree) = self.tree.as_ref() else {
            return Vec::new();
        };
        let range = range.start.min(rope.len_bytes())..range.end.min(rope.len_bytes());
        if range.is_empty() {
            return Vec::new();
        }

        let query = self.config.highlights();
        let mut cursor = QueryCursor::new();
        cursor.set_byte_range(range.clone());
        let text = |node: Node<'_>| {
            rope.byte_slice(node.byte_range())
                .chunks()
                .map(str::as_bytes)
        };
        let start = Instant::now();
        let mut timed_out = |_: &tree_sitter::QueryCursorState| start.elapsed() > budget;
        let options = QueryCursorOptions::new().progress_callback(&mut timed_out);
        let mut captures = cursor.captures_with_options(query, tree.root_node(), text, options);

        // (start, end, pattern_index, capture_index)
        let mut found: Vec<(usize, usize, usize, u32)> = Vec::new();
        while let Some((query_match, capture_ix)) = captures.next() {
            let capture = query_match.captures[*capture_ix];
            let node_range = capture.node.byte_range();
            let start = node_range.start.max(range.start);
            let end = node_range.end.min(range.end);
            if start < end {
                found.push((start, end, query_match.pattern_index, capture.index));
            }
        }
        resolve_overlaps(range, found)
    }
}

/// Flattens overlapping captures into disjoint spans by painting a per-byte map.
fn resolve_overlaps(
    range: Range<usize>,
    mut found: Vec<(usize, usize, usize, u32)>,
) -> Vec<HighlightSpan> {
    // Paint outer nodes first and later patterns first, so inner nodes and
    // earlier patterns overwrite them.
    found.sort_by(|a, b| (b.1 - b.0).cmp(&(a.1 - a.0)).then(b.2.cmp(&a.2)));
    let mut paint: Vec<Option<u32>> = vec![None; range.len()];
    for (start, end, _, capture) in found {
        paint[start - range.start..end - range.start].fill(Some(capture));
    }

    let mut spans: Vec<HighlightSpan> = Vec::new();
    for (offset, capture) in paint.into_iter().enumerate() {
        let Some(capture) = capture else { continue };
        let byte = range.start + offset;
        match spans.last_mut() {
            Some(last) if last.end_byte == byte && last.capture == capture => last.end_byte += 1,
            _ => spans.push(HighlightSpan {
                start_byte: byte,
                end_byte: byte + 1,
                capture,
            }),
        }
    }
    spans
}
