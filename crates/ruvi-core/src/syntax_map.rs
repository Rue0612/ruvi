//! Per-buffer syntax trees kept in sync with buffer edits, for the editor.
//!
//! [`SyntaxMap::sync`] runs once per frame: it attaches a grammar to newly
//! visible buffers (by file path, or by filetype for a buffer with no file
//! such as a review's draft), feeds pending edits to their trees, and
//! parses within a time budget. Large files finish over several frames.

use std::cell::OnceCell;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ropey::Rope;

use crate::buffer::{Buffer, SyntaxEdits};
use crate::coords::BufferRow;
use crate::editor::{BufferId, IndentWidths};
use crate::highlight::{HighlightGroup, RowHighlights};
use crate::treesitter::{FoldRange, GrammarRegistry, Syntax, SyntaxError};

struct Entry {
    /// Path the grammar was detected from (re-detected when it changes).
    path: Option<PathBuf>,
    /// Filetype the grammar was picked by when there is no path.
    filetype: Option<String>,
    /// `None` when no grammar applies to this buffer.
    syntax: Option<Syntax>,
    /// Capture index → highlight group for this grammar's query.
    groups: Vec<Option<HighlightGroup>>,
    /// Fold ranges of the current tree, computed on first use: querying
    /// `folds.scm` over a whole big file costs milliseconds, too much to
    /// repeat after every keystroke when nothing asks for the folds.
    folds: OnceCell<Vec<FoldRange>>,
    /// `folds` lags behind the tree.
    folds_dirty: bool,
}

/// The longest that finding the colors of a buffer's visible rows may hold up a
/// frame. Rows it does not get to stay plain in that frame.
const QUERY_BUDGET: Duration = Duration::from_millis(4);

/// Syntax state for every buffer, driven by a [`GrammarRegistry`].
pub struct SyntaxMap {
    registry: Option<Arc<GrammarRegistry>>,
    entries: BTreeMap<BufferId, Entry>,
    /// Edits drained from buffers by the last [`SyntaxMap::sync`] calls.
    drained: Vec<(BufferId, SyntaxEdits)>,
    /// [`QUERY_BUDGET`], or more in tests, which can't count on 4 ms.
    pub(crate) query_budget: Duration,
}

impl Default for SyntaxMap {
    fn default() -> Self {
        Self {
            registry: None,
            entries: BTreeMap::new(),
            drained: Vec::new(),
            query_budget: QUERY_BUDGET,
        }
    }
}

impl std::fmt::Debug for SyntaxMap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SyntaxMap")
            .field("buffers", &self.entries.len())
            .finish_non_exhaustive()
    }
}

impl SyntaxMap {
    /// Where the grammars come from.
    pub(crate) const fn registry(&self) -> Option<&Arc<GrammarRegistry>> {
        self.registry.as_ref()
    }

    /// Uses `registry` to find grammars; all buffers are re-detected.
    pub fn set_registry(&mut self, registry: Arc<GrammarRegistry>) {
        self.registry = Some(registry);
        self.entries.clear();
    }

    /// Updates the syntax trees of `visible` buffers, spending at most `budget` parsing.
    ///
    /// Buffers that no longer exist are forgotten. Returns `true` when some
    /// parse is still unfinished and `sync` should run again soon.
    pub fn sync(
        &mut self,
        buffers: &mut BTreeMap<BufferId, Buffer>,
        visible: &[BufferId],
        budget: Duration,
    ) -> bool {
        self.entries.retain(|id, _| buffers.contains_key(id));
        let Some(registry) = self.registry.clone() else {
            return false;
        };
        let start = Instant::now();
        let mut pending = false;
        for &id in visible {
            let Some(buf) = buffers.get_mut(&id) else {
                continue;
            };
            let path = buf.path().cloned();
            let filetype = buf.filetype().map(str::to_owned);
            let stale =
                (self.entries.get(&id)).is_none_or(|e| e.path != path || e.filetype != filetype);
            if stale {
                // A fresh tree parses the whole text; earlier edits are irrelevant.
                record(&mut self.drained, id, buf.take_syntax_edits());
                self.entries
                    .insert(id, new_entry(&registry, path, filetype));
            }
            let Some(entry) = self.entries.get_mut(&id) else {
                continue;
            };
            let edits = buf.take_syntax_edits();
            let Some(syntax) = entry.syntax.as_mut() else {
                record(&mut self.drained, id, edits);
                continue;
            };
            match &edits {
                SyntaxEdits::Incremental(edits) => syntax.edit(edits),
                SyntaxEdits::Reset => syntax.invalidate(),
            }
            record(&mut self.drained, id, edits);
            let needs_parse = syntax.tree().is_none() || syntax.is_paused() || stale_tree(syntax);
            if needs_parse {
                entry.folds_dirty = true;
                let left = budget.saturating_sub(start.elapsed());
                if matches!(syntax.parse(buf.rope(), left), Err(SyntaxError::Timeout)) {
                    pending = true;
                }
            }
            // Fold ranges are dropped once per finished parse and recomputed
            // when next asked for.
            if entry.folds_dirty && !syntax.is_paused() {
                entry.folds = OnceCell::new();
                entry.folds_dirty = false;
            }
        }
        pending
    }

    /// Takes the buffer edits that [`SyntaxMap::sync`] consumed since the last
    /// call, in order, so other row-based state (closed folds) can follow them.
    pub fn take_drained_edits(&mut self) -> Vec<(BufferId, SyntaxEdits)> {
        std::mem::take(&mut self.drained)
    }

    /// Highlight spans for `rows` of buffer `id`, keyed by row.
    #[must_use]
    pub fn row_highlights(
        &self,
        id: BufferId,
        rope: &Rope,
        rows: std::ops::Range<usize>,
    ) -> BTreeMap<BufferRow, RowHighlights> {
        self.row_highlights_ranges(id, rope, &[rows])
    }

    /// Highlight spans for disjoint row `ranges` of buffer `id`, keyed by row,
    /// sharing a single query budget across all segments.
    #[must_use]
    pub fn row_highlights_ranges(
        &self,
        id: BufferId,
        rope: &Rope,
        ranges: &[std::ops::Range<usize>],
    ) -> BTreeMap<BufferRow, RowHighlights> {
        let mut out: BTreeMap<BufferRow, RowHighlights> = BTreeMap::new();
        let Some(entry) = self.entries.get(&id) else {
            return out;
        };
        let Some(syntax) = entry.syntax.as_ref() else {
            return out;
        };
        let lines = rope.len_lines();
        let started = Instant::now();
        for rows in ranges {
            let first = rows.start.min(lines);
            let last = rows.end.min(lines);
            if first >= last {
                continue;
            }
            let remaining = self.query_budget.saturating_sub(started.elapsed());
            if remaining.is_zero() {
                break;
            }
            let start_byte = rope.line_to_byte(first);
            let end_byte = rope.line_to_byte(last);
            let spans = syntax.highlights(rope, start_byte..end_byte, remaining);
            for span in spans {
                let Some(group) = entry.groups.get(span.capture as usize).copied().flatten() else {
                    continue;
                };
                // Split multi-line spans (block comments, strings) per row.
                let mut row = rope.byte_to_line(span.start_byte);
                let mut from = span.start_byte;
                while from < span.end_byte && row < last {
                    let row_start = rope.line_to_byte(row);
                    let row_end = rope.line_to_byte(row + 1).min(span.end_byte);
                    if row_end > from {
                        out.entry(BufferRow(row)).or_default().push((
                            from - row_start,
                            row_end - row_start,
                            group,
                        ));
                    }
                    from = row_end;
                    row += 1;
                }
            }
        }
        out
    }

    /// Foldable row ranges of buffer `id` (empty without a grammar or
    /// `folds.scm`). `rope` is the buffer's text; computed once per parse.
    #[must_use]
    pub fn fold_ranges(&self, id: BufferId, rope: &Rope) -> &[FoldRange] {
        let Some(entry) = self.entries.get(&id) else {
            return &[];
        };
        entry.folds.get_or_init(|| {
            entry
                .syntax
                .as_ref()
                .map_or_else(Vec::new, |s| s.fold_ranges(rope))
        })
    }

    /// The [`SyntaxMap::fold_ranges`] of buffer `id` that start on a row in
    /// `rows`, without querying the whole file when they are not cached yet.
    #[must_use]
    pub fn fold_ranges_starting_in(
        &self,
        id: BufferId,
        rope: &Rope,
        rows: std::ops::Range<usize>,
    ) -> Vec<FoldRange> {
        let Some(entry) = self.entries.get(&id) else {
            return Vec::new();
        };
        if let Some(folds) = entry.folds.get() {
            return folds
                .iter()
                .filter(|f| rows.contains(&f.start_row))
                .copied()
                .collect();
        }
        entry
            .syntax
            .as_ref()
            .map_or_else(Vec::new, |s| s.fold_ranges_starting_in(rope, rows))
    }

    /// indent-blankline's scope around `(row, byte_col)` in buffer `id`: the
    /// innermost named node over `(row, 0)..(row, byte_col)` or an ancestor
    /// whose type makes a scope in this language. Returns its start row,
    /// end row and exclusive end byte column.
    #[must_use]
    pub fn indent_scope(
        &self,
        id: BufferId,
        row: usize,
        byte_col: usize,
    ) -> Option<(usize, usize, usize)> {
        let syntax = self.entries.get(&id)?.syntax.as_ref()?;
        let lang = syntax.config().name();
        let types = crate::indent_guides::scope_node_types(lang)?;
        let tree = syntax.tree()?;
        let mut node = tree.root_node().named_descendant_for_point_range(
            tree_sitter::Point::new(row, 0),
            tree_sitter::Point::new(row, byte_col),
        );
        while let Some(n) = node {
            if n.end_byte() <= n.start_byte() {
                break;
            }
            let kind = n.kind();
            if types.contains(&kind) && !crate::indent_guides::excluded_scope_node(lang, kind) {
                let end = n.end_position();
                return Some((n.start_position().row, end.row, end.column));
            }
            node = n.parent();
        }
        None
    }

    /// [`Syntax::indent_columns`] for row `row` of buffer `id`.
    #[must_use]
    pub fn indent_columns(
        &self,
        id: BufferId,
        rope: &Rope,
        row: usize,
        widths: IndentWidths,
    ) -> Option<usize> {
        self.entries
            .get(&id)?
            .syntax
            .as_ref()?
            .indent_columns(rope, row, widths)
    }

    /// Grammar name attached to buffer `id`, if any.
    #[must_use]
    pub fn language(&self, id: BufferId) -> Option<&str> {
        self.entries
            .get(&id)?
            .syntax
            .as_ref()
            .map(|s| s.config().name())
    }
}

/// A tree exists but is older than the text only while paused; otherwise
/// edits were applied and the incremental parse must run.
fn stale_tree(syntax: &Syntax) -> bool {
    syntax.has_pending_edits()
}

fn record(drained: &mut Vec<(BufferId, SyntaxEdits)>, id: BufferId, edits: SyntaxEdits) {
    if !matches!(&edits, SyntaxEdits::Incremental(e) if e.is_empty()) {
        drained.push((id, edits));
    }
}

fn new_entry(registry: &GrammarRegistry, path: Option<PathBuf>, filetype: Option<String>) -> Entry {
    // A buffer with a file goes by the file's name; one with no file by its
    // filetype, when a grammar has that name.
    let by_filetype = || {
        let name = filetype.clone().filter(|_| path.is_none())?;
        registry.available().contains(&name).then_some(name)
    };
    let syntax = path
        .as_deref()
        .and_then(|p| registry.detect(p))
        .or_else(by_filetype)
        .and_then(|name| match registry.load(&name) {
            Ok(config) => Some(config),
            Err(err) => {
                log::warn!("syntax highlighting off: {err}");
                None
            }
        })
        .and_then(|config| Syntax::new(config).ok());
    let groups = syntax.as_ref().map_or_else(Vec::new, Syntax::groups);
    Entry {
        path,
        filetype,
        syntax,
        groups,
        folds: OnceCell::new(),
        folds_dirty: true,
    }
}

#[cfg(test)]
#[path = "syntax_map_tests.rs"]
mod tests;
