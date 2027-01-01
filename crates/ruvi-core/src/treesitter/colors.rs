//! The colors of a file's text, with those of the languages inside it
//! (decision 0148), found a part at a time.

use std::collections::BTreeMap;
use std::ops::Range;
use std::time::{Duration, Instant};

use ropey::Rope;
use tree_sitter::Range as TextRange;

use super::injections::Injected;
use super::language::GrammarRegistry;
use super::syntax::Syntax;
use crate::coords::BufferRow;
use crate::highlight::{HighlightGroup, RowHighlights};
use crate::tx::InputEdit;

/// How many languages may be inside each other: CSS in HTML in Markdown.
const MAX_DEPTH: usize = 3;
/// How many trees of inner languages a file keeps, and how many colored rows.
const MAX_LAYERS: usize = 256;
const MAX_ROWS: usize = 4096;
/// Rows that no frame finishes get twice the time in the next one, this many
/// times, and after [`MAX_TRIES`] they keep the colors found so far.
const MAX_DOUBLINGS: u32 = 2;
const MAX_TRIES: u32 = 4;

/// A part of a text and its color. `None` is the color of plain text, also
/// where the language around it has another one.
pub(super) type Paint = (Range<usize>, Option<HighlightGroup>);

/// The tree of a part of the file in another language.
struct Layer {
    /// The file's bytes from its first to its last one.
    bytes: Range<usize>,
    language: String,
    syntax: Syntax,
}

/// The colors of a file. They stay until its text changes, so a frame goes on
/// where the one before ran out of time.
#[derive(Default)]
pub(crate) struct Colors {
    rows: BTreeMap<usize, RowHighlights>,
    layers: Vec<Layer>,
    /// Frames in a row that finished no row.
    tries: u32,
    /// The last frame had to stop while it parsed an inner language.
    parsing: bool,
}

/// What the colors are found from.
#[derive(Clone, Copy)]
pub(crate) struct Source<'a> {
    pub(crate) registry: &'a GrammarRegistry,
    pub(crate) syntax: &'a Syntax,
    pub(crate) rope: &'a Rope,
}

impl Colors {
    /// Forgets the colors, because the file's own tree changed.
    pub(crate) fn forget(&mut self) {
        self.rows.clear();
        self.tries = 0;
    }

    /// Forgets everything, because the whole text was replaced.
    pub(crate) fn reset(&mut self) {
        *self = Self::default();
    }

    /// Moves the trees of the inner languages along with `edits`.
    pub(crate) fn edit(&mut self, edits: &[InputEdit]) {
        if edits.is_empty() {
            return;
        }
        self.forget();
        self.layers.retain_mut(|layer| layer.edit(edits));
    }

    /// Adds the colors of the rows in `ranges` to `out`, for at most `budget`.
    /// `false` when there was no time for some of them.
    pub(crate) fn rows(
        &mut self,
        source: Source<'_>,
        ranges: &[Range<usize>],
        budget: Duration,
        out: &mut BTreeMap<BufferRow, RowHighlights>,
    ) -> bool {
        if source.syntax.tree().is_none() {
            return true;
        }
        if self.tries == 0 && self.rows.len() > MAX_ROWS {
            self.rows.clear();
        }
        let budget = budget * 2_u32.pow(self.tries.min(MAX_DOUBLINGS));
        let deadline = Instant::now() + budget;
        let lines = source.rope.len_lines();
        let mut finished = true;
        for range in ranges {
            let mut row = range.start;
            let end = range.end.min(lines);
            while row < end {
                if let Some(known) = self.rows.get(&row) {
                    if !known.is_empty() {
                        out.insert(BufferRow(row), known.clone());
                    }
                    row += 1;
                    continue;
                }
                let next_known = self.rows.range(row..end).next().map_or(end, |(r, _)| *r);
                finished &= Instant::now() < deadline
                    && self.find_rows(source, row..next_known, deadline, out);
                row = next_known;
            }
        }
        finished
    }

    /// Finds the colors of `rows`, which are not known, and adds them to `out`.
    fn find_rows(
        &mut self,
        source: Source<'_>,
        rows: Range<usize>,
        deadline: Instant,
        out: &mut BTreeMap<BufferRow, RowHighlights>,
    ) -> bool {
        let rope = source.rope;
        let bytes = rope.line_to_byte(rows.start)..rope.line_to_byte(rows.end);
        let (paint, reached) = self.find(source, bytes.clone(), deadline);
        let mut found = by_row(rope, paint);
        let mut known = if reached >= bytes.end {
            rows.end
        } else {
            rope.byte_to_line(reached).max(rows.start)
        };
        if known > rows.start {
            self.tries = 0;
        } else {
            self.tries += 1;
            if self.tries >= MAX_TRIES && !self.parsing {
                known = rows.end;
                self.tries = 0;
            }
        }
        for row in rows.clone() {
            let colors = found.remove(&row).unwrap_or_default();
            if !colors.is_empty() {
                out.insert(BufferRow(row), colors.clone());
            }
            if row < known {
                self.rows.insert(row, colors);
            }
        }
        known == rows.end
    }

    /// The colors of `bytes`, in order and apart from each other, and the byte
    /// up to which they are all found.
    pub(super) fn find(
        &mut self,
        source: Source<'_>,
        bytes: Range<usize>,
        deadline: Instant,
    ) -> (Vec<Paint>, usize) {
        if self.tries == 0 && self.layers.len() >= MAX_LAYERS {
            self.layers.clear();
        }
        self.parsing = false;
        self.find_in(source, bytes, None, 0, deadline)
    }

    /// [`Self::find`] in one language, `depth` languages deep. `inside` is its
    /// text, when it is only a part of the file.
    fn find_in(
        &mut self,
        source: Source<'_>,
        bytes: Range<usize>,
        inside: Option<&[TextRange]>,
        depth: usize,
        deadline: Instant,
    ) -> (Vec<Paint>, usize) {
        let Source { syntax, rope, .. } = source;
        let Some(tree) = syntax.tree().filter(|_| Instant::now() < deadline) else {
            return (Vec::new(), bytes.start);
        };
        let (spans, mut reached) = syntax.highlights_until(rope, bytes.clone(), halfway(deadline));
        let config = syntax.config();
        let own = spans
            .into_iter()
            .map(|span| (span.start_byte..span.end_byte, config.group(span.capture)));
        let own: Vec<Paint> = match inside {
            Some(inside) => only_inside(own, inside),
            None => own.collect(),
        };
        if depth == MAX_DEPTH {
            return (own, reached);
        }
        let (injected, all_until) = config.injected(
            (tree, rope),
            bytes.start..reached,
            inside,
            halfway(deadline),
        );
        reached = reached.min(all_until);
        let mut inner = Vec::new();
        for part in injected {
            let from = part.bytes.start.max(bytes.start);
            let until = part.bytes.end.min(bytes.end);
            if from >= until {
                continue;
            }
            if Instant::now() >= deadline {
                reached = reached.min(from);
                break;
            }
            let (paint, found_until) =
                self.find_injected(source, &part, from..until, depth + 1, deadline);
            inner.extend(paint);
            if found_until < until {
                reached = reached.min(found_until);
            }
        }
        (paint_over(own, inner), reached)
    }

    /// The colors of `bytes`, which are in the part `injected` of the file.
    fn find_injected(
        &mut self,
        source: Source<'_>,
        injected: &Injected,
        bytes: Range<usize>,
        depth: usize,
        deadline: Instant,
    ) -> (Vec<Paint>, usize) {
        let Some(mut layer) = self.take_layer(source.registry, injected) else {
            return (Vec::new(), bytes.end);
        };
        let budget = deadline.saturating_duration_since(Instant::now());
        let parsed = layer
            .syntax
            .parse_ranges(source.rope, &injected.ranges, budget)
            .is_ok();
        self.parsing |= !parsed;
        // Without a new tree, the one from before the edit is close.
        let inner = Source {
            syntax: &layer.syntax,
            ..source
        };
        let inside = Some(injected.ranges.as_slice());
        let (paint, reached) = self.find_in(inner, bytes.clone(), inside, depth, deadline);
        if !parsed || self.layers.len() < MAX_LAYERS {
            self.layers.push(layer);
        }
        (paint, if parsed { reached } else { bytes.start })
    }

    /// The tree kept for `injected`, or a new one. `None` when its language has
    /// no grammar that is ready to use.
    fn take_layer(&mut self, registry: &GrammarRegistry, injected: &Injected) -> Option<Layer> {
        let language = registry.named(&injected.language)?;
        let same =
            |layer: &Layer| layer.bytes.start == injected.bytes.start && layer.language == language;
        let mut layer = if let Some(at) = self.layers.iter().position(same) {
            self.layers.swap_remove(at)
        } else {
            Layer {
                bytes: Range::default(),
                syntax: Syntax::new(registry.load_built(&language)?).ok()?,
                language,
            }
        };
        layer.bytes = injected.bytes.clone();
        Some(layer)
    }
}

impl Layer {
    /// Moves the layer along with `edits`. `false` when one of them replaced
    /// its first byte, so that nothing finds it again.
    fn edit(&mut self, edits: &[InputEdit]) -> bool {
        let mut inside = false;
        for edit in edits {
            let moved = |byte: usize| byte - edit.old_end_byte + edit.new_end_byte;
            if edit.old_end_byte < self.bytes.start {
                self.bytes = moved(self.bytes.start)..moved(self.bytes.end);
            } else if edit.start_byte <= self.bytes.end {
                if edit.start_byte < self.bytes.start {
                    return false;
                }
                inside = true;
                self.bytes.end = if edit.old_end_byte <= self.bytes.end {
                    moved(self.bytes.end)
                } else {
                    edit.new_end_byte
                };
            }
        }
        if inside {
            self.syntax.edit(edits);
        } else {
            self.syntax.move_by(edits);
        }
        true
    }
}

/// Half of the time that is left, so that what comes next has some too, and
/// at least one row gets all its colors.
fn halfway(deadline: Instant) -> Instant {
    let now = Instant::now();
    now + deadline.saturating_duration_since(now) / 2
}

/// Keeps the parts of `paint` that are in `ranges`. Both are in order.
fn only_inside(paint: impl Iterator<Item = Paint>, ranges: &[TextRange]) -> Vec<Paint> {
    let mut kept = Vec::new();
    let mut first = 0;
    for (bytes, color) in paint {
        while ranges
            .get(first)
            .is_some_and(|range| range.end_byte <= bytes.start)
        {
            first += 1;
        }
        let over = ranges[first..]
            .iter()
            .take_while(|range| range.start_byte < bytes.end);
        kept.extend(over.map(|range| {
            let part = bytes.start.max(range.start_byte)..bytes.end.min(range.end_byte);
            (part, color)
        }));
    }
    kept
}

/// `under` with `over` on top. Both are in order and apart from each other, and
/// so is the result.
fn paint_over(under: Vec<Paint>, over: Vec<Paint>) -> Vec<Paint> {
    if over.is_empty() {
        return under;
    }
    let mut painted = Vec::with_capacity(under.len() + over.len());
    let mut over = over.into_iter().peekable();
    for (bytes, color) in under {
        let mut from = bytes.start;
        while let Some(top) = over.next_if(|(top, _)| top.start < bytes.end) {
            if from < top.0.start {
                painted.push((from..top.0.start, color));
            }
            from = from.max(top.0.end);
            painted.push(top);
        }
        // The last one on top may go on over the next ones of `under`.
        if let Some((top, _)) = painted.last() {
            from = from.max(top.end);
        }
        if from < bytes.end {
            painted.push((from..bytes.end, color));
        }
    }
    painted.extend(over);
    painted
}

/// `paint` by row, with bytes counted from the start of each row. What goes
/// over several rows, such as a comment, is cut at each of them.
fn by_row(rope: &Rope, paint: Vec<Paint>) -> BTreeMap<usize, RowHighlights> {
    let mut rows: BTreeMap<usize, RowHighlights> = BTreeMap::new();
    for (bytes, color) in paint {
        let Some(group) = color else { continue };
        let mut from = bytes.start;
        let mut row = rope.byte_to_line(from);
        while from < bytes.end {
            let row_start = rope.line_to_byte(row);
            let until = rope.line_to_byte(row + 1).min(bytes.end);
            let colors = rows.entry(row).or_default();
            colors.push((from - row_start, until - row_start, group));
            from = until;
            row += 1;
        }
    }
    rows
}

#[cfg(test)]
#[path = "colors_tests.rs"]
mod tests;
