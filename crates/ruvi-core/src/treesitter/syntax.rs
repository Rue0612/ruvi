//! Incremental parsing with a time budget and viewport-bounded highlighting.

use std::ops::ControlFlow;
use std::ops::Range;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ropey::Rope;
use tree_sitter::{
    Node, ParseOptions, Parser, Point, QueryCursor, Range as TextRange, StreamingIterator, Tree,
};

use super::captures::captures_within;
use super::highlights::{Found, resolve_overlaps};
use super::language::LanguageConfig;
use crate::tx::InputEdit;

/// Errors raised while setting up or running a parse.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SyntaxError {
    /// The grammar's ABI is incompatible with the linked Tree-sitter runtime.
    #[error("incompatible tree-sitter grammar `{0}`")]
    IncompatibleGrammar(String),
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

/// A foldable range of buffer rows (both inclusive, `end_row > start_row`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FoldRange {
    /// First row of the fold (stays visible when closed).
    pub start_row: usize,
    /// Last row of the fold.
    pub end_row: usize,
}

/// The syntax tree of one buffer, kept up to date incrementally.
pub struct Syntax {
    config: Arc<LanguageConfig>,
    parser: Parser,
    tree: Option<Tree>,
    /// A budgeted parse was paused and can be resumed with unchanged text.
    paused: bool,
    /// Edits were applied to the tree since the last completed parse.
    edited: bool,
}

impl std::fmt::Debug for Syntax {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Syntax")
            .field("language", &self.config.name())
            .field("has_tree", &self.tree.is_some())
            .field("paused", &self.paused)
            .finish_non_exhaustive()
    }
}

impl Syntax {
    /// Creates an empty syntax state for a loaded grammar. Call [`Syntax::parse`] next.
    ///
    /// # Errors
    /// Fails when the grammar's ABI is incompatible with the Tree-sitter runtime.
    pub fn new(config: Arc<LanguageConfig>) -> Result<Self, SyntaxError> {
        let mut parser = Parser::new();
        parser
            .set_language(config.language())
            .map_err(|_| SyntaxError::IncompatibleGrammar(config.name().to_owned()))?;
        Ok(Self {
            config,
            parser,
            tree: None,
            paused: false,
            edited: false,
        })
    }

    /// The grammar in use.
    #[must_use]
    pub fn config(&self) -> &Arc<LanguageConfig> {
        &self.config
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

    /// Returns `true` when edits were applied since the last completed parse.
    #[must_use]
    pub const fn has_pending_edits(&self) -> bool {
        self.edited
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
        self.edited = true;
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

    /// [`Syntax::edit`] for edits that change none of this tree's text, only
    /// where it is, so the tree stays right.
    pub(super) fn move_by(&mut self, edits: &[InputEdit]) {
        let edited = self.edited;
        self.edit(edits);
        self.edited = edited;
    }

    /// [`Syntax::parse`] of only the `ranges` of `rope`, in order, unless the
    /// tree is right already.
    pub(super) fn parse_ranges(
        &mut self,
        rope: &Rope,
        ranges: &[TextRange],
        budget: Duration,
    ) -> Result<(), SyntaxError> {
        let same_tree = |tree: &Tree| tree.included_ranges() == ranges;
        if !self.edited && !self.paused && self.tree.as_ref().is_some_and(same_tree) {
            return Ok(());
        }
        if self.parser.included_ranges() != ranges {
            self.parser.reset();
            self.paused = false;
            if self.parser.set_included_ranges(ranges).is_err() {
                // They are in order, so this can't happen. No tree, no colors.
                self.tree = None;
                return Ok(());
            }
        }
        self.parse(rope, budget)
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
        let mut timed_out = |_: &tree_sitter::ParseState| {
            if start.elapsed() > budget {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        };
        let options = ParseOptions::new().progress_callback(&mut timed_out);
        let parsed = self
            .parser
            .parse_with_options(&mut read, self.tree.as_ref(), Some(options));
        if let Some(tree) = parsed {
            self.tree = Some(tree);
            self.paused = false;
            self.edited = false;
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
    /// node, the last pattern in `highlights.scm` wins, as in Tree-sitter and
    /// Neovim. A pattern's `priority` comes before both. Querying stops after
    /// `budget`, returning whatever was collected.
    #[must_use]
    pub fn highlights(
        &self,
        rope: &Rope,
        range: Range<usize>,
        budget: Duration,
    ) -> Vec<HighlightSpan> {
        self.highlights_until(rope, range, Instant::now() + budget)
            .0
    }

    /// [`Syntax::highlights`] until `deadline`, and the byte up to which they
    /// are all found.
    pub(super) fn highlights_until(
        &self,
        rope: &Rope,
        range: Range<usize>,
        deadline: Instant,
    ) -> (Vec<HighlightSpan>, usize) {
        let range = range.start.min(rope.len_bytes())..range.end.min(rope.len_bytes());
        let Some(tree) = self.tree.as_ref().filter(|_| !range.is_empty()) else {
            return (Vec::new(), range.end);
        };

        let highlights = &self.config.highlights;
        let mut found: Vec<Found> = Vec::new();
        let query = highlights.query();
        let source = (tree, rope);
        let reached = captures_within(query, source, range.clone(), deadline, |by, capture| {
            if !highlights.is_color(capture.index) {
                return;
            }
            let node_range = capture.node.byte_range();
            let start = node_range.start.max(range.start);
            let end = node_range.end.min(range.end);
            if start < end {
                found.push(Found {
                    start,
                    end,
                    priority: highlights.priority(by.pattern_index),
                    node_len: node_range.len(),
                    pattern: by.pattern_index,
                    capture: capture.index,
                });
            }
        });
        (resolve_overlaps(found), reached)
    }
}

impl Syntax {
    /// Foldable row ranges from the grammar's `folds.scm` (`@fold` captures).
    ///
    /// Follows Neovim's Tree-sitter `foldexpr`: a node folds from its start
    /// row to its end row (minus one when it ends at column 0), single-row
    /// nodes are skipped, `#trim!` drops trailing blank rows, and when several
    /// folds start on one row only the largest is kept. Sorted by start row.
    #[must_use]
    pub fn fold_ranges(&self, rope: &Rope) -> Vec<FoldRange> {
        self.fold_ranges_starting_in(rope, 0..usize::MAX)
    }

    /// The [`Syntax::fold_ranges`] that start on a row in `rows`. Only the
    /// nodes over those rows are queried, so this stays cheap in big files.
    #[must_use]
    pub fn fold_ranges_starting_in(&self, rope: &Rope, rows: Range<usize>) -> Vec<FoldRange> {
        let (Some(tree), Some(query)) = (self.tree.as_ref(), self.config.folds()) else {
            return Vec::new();
        };
        let Some(fold_ix) = query.capture_index_for_name("fold") else {
            return Vec::new();
        };
        let trims: Vec<bool> = (0..query.pattern_count())
            .map(|p| {
                query
                    .general_predicates(p)
                    .iter()
                    .any(|pred| pred.operator.as_ref() == "trim!")
            })
            .collect();
        let text = |node: Node<'_>| {
            rope.byte_slice(node.byte_range())
                .chunks()
                .map(str::as_bytes)
        };
        let mut cursor = QueryCursor::new();
        if rows != (0..usize::MAX) {
            cursor.set_point_range(Point::new(rows.start, 0)..Point::new(rows.end, 0));
        }
        let mut matches = cursor.matches(query, tree.root_node(), text);
        let mut by_start: std::collections::BTreeMap<usize, usize> =
            std::collections::BTreeMap::new();
        while let Some(m) = matches.next() {
            for capture in m.captures().iter().filter(|c| c.index == fold_ix) {
                let start = capture.node.start_position();
                let end = capture.node.end_position();
                let mut end_row = if end.column == 0 && end.row > start.row {
                    end.row - 1
                } else {
                    end.row
                };
                if trims.get(m.pattern_index).copied().unwrap_or(false) {
                    while end_row > start.row
                        && rope
                            .get_line(end_row)
                            .is_some_and(|l| l.chars().all(char::is_whitespace))
                    {
                        end_row -= 1;
                    }
                }
                if end_row > start.row && rows.contains(&start.row) {
                    let slot = by_start.entry(start.row).or_insert(end_row);
                    *slot = (*slot).max(end_row);
                }
            }
        }
        by_start
            .into_iter()
            .map(|(start_row, end_row)| FoldRange { start_row, end_row })
            .collect()
    }
}
