//! Indentation from the syntax tree: a port of `indent.lua` from
//! nvim-treesitter (Apache-2.0), which Rue's Neovim uses as `indentexpr`.
//! The `@indent.*` captures of a package's `indents.scm` drive it, and the
//! names below follow the original.

use std::collections::HashMap;

use ropey::Rope;
use tree_sitter::{Node, Point, Query, QueryCursor, QueryPredicateArg, StreamingIterator, Tree};

use super::syntax::Syntax;
use crate::editor::IndentWidths;

/// `#set!` values of the pattern that captured a node.
type Settings = HashMap<String, Option<String>>;

/// Captured nodes by capture name, then node id.
type Captures = HashMap<String, HashMap<usize, Settings>>;

impl Syntax {
    /// The columns row `row` should be indented by. `None` leaves the line as
    /// it is: no `indents.scm`, no up to date tree, or the query says so.
    #[must_use]
    pub fn indent_columns(&self, rope: &Rope, row: usize, widths: IndentWidths) -> Option<usize> {
        if self.is_paused() || self.has_pending_edits() || row >= rope.len_lines() {
            return None;
        }
        let query = self.config().indents()?;
        let lines = Lines { rope, widths };
        lines.indent(self.tree()?, query, row)
    }
}

/// The buffer's text as `indent.lua` reads it.
#[derive(Clone, Copy)]
struct Lines<'a> {
    rope: &'a Rope,
    widths: IndentWidths,
}

impl Lines<'_> {
    fn line(self, row: usize) -> String {
        let mut line = self.rope.line(row).to_string();
        line.truncate(line.trim_end_matches(['\n', '\r']).len());
        line
    }

    /// Bytes of white space that start the line.
    fn leading(self, row: usize) -> usize {
        let line = self.line(row);
        line.len() - line.trim_start().len()
    }

    /// Screen columns of the line's indent.
    fn indent_of(self, row: usize) -> usize {
        let tabstop = self.widths.tabstop.max(1);
        self.rope
            .line(row)
            .chars()
            .take_while(|&c| c == ' ' || c == '\t')
            .fold(0, |col, c| match c {
                '\t' => col - col % tabstop + tabstop,
                _ => col + 1,
            })
    }

    fn node_at(root: Node<'_>, row: usize, col: usize) -> Option<Node<'_>> {
        root.descendant_for_point_range(Point::new(row, col), Point::new(row, col + 1))
    }

    /// The node whose ancestors decide the indent of `row`. A blank line has
    /// none of its own, so the end of the line above stands for it.
    fn target<'t>(self, root: Node<'t>, query: &Query, row: usize) -> Option<Node<'t>> {
        let first_of_row = Self::node_at(root, row, self.leading(row));
        if !self.line(row).trim().is_empty() {
            return first_of_row;
        }
        let prev = (0..row).rev().find(|&r| !self.line(r).trim().is_empty())?;
        let indent = self.leading(prev);
        let text = self.line(prev);
        let mut len = text.trim().len();
        let mut node = Self::node_at(root, prev, indent + len - 1);
        if let Some(last) = node
            && last.kind().contains("comment")
            && let Some(first) = Self::node_at(root, prev, indent)
            && first.id() != last.id()
        {
            let end = last.start_position().column.saturating_sub(indent);
            let code = text.trim().get(..end).map_or("", str::trim);
            len = code.len();
            node = Self::node_at(root, prev, (indent + len).saturating_sub(1));
        }
        let ends = node.is_some_and(|n| {
            self.captures(root, query, n)
                .get("indent.end")
                .is_some_and(|nodes| nodes.contains_key(&n.id()))
        });
        if ends { first_of_row } else { node }
    }

    /// Captures around `near`: those of its top level item, which holds all
    /// its ancestors, so a big file is not queried whole.
    fn captures(self, root: Node<'_>, query: &Query, near: Node<'_>) -> Captures {
        let mut item = near;
        while let Some(parent) = item.parent()
            && parent.id() != root.id()
        {
            item = parent;
        }
        let mut cursor = QueryCursor::new();
        cursor.set_byte_range(item.start_byte()..item.end_byte().max(item.start_byte() + 1));
        let text = |node: Node<'_>| {
            self.rope
                .byte_slice(node.byte_range())
                .chunks()
                .map(str::as_bytes)
        };
        // In node order, then pattern order, as Neovim reads them: of two
        // patterns on one node, the later one's `#set!` values count.
        let mut matches = cursor.captures(query, root, text);
        let mut captures = Captures::new();
        while let Some((found, index)) = matches.next() {
            if !predicates_hold(query, found) {
                continue;
            }
            let settings: Settings = query
                .property_settings(found.pattern_index)
                .iter()
                .map(|p| (p.key.to_string(), p.value.as_ref().map(ToString::to_string)))
                .collect();
            let capture = found.captures()[*index];
            let name = query.capture_names()[capture.index as usize];
            captures
                .entry(name.to_owned())
                .or_default()
                .insert(capture.node.id(), settings);
        }
        captures
    }

    fn indent(self, tree: &Tree, query: &Query, row: usize) -> Option<usize> {
        let root = tree.root_node();
        let start = root.start_position();
        let end = root.end_position();
        let last_line = row + 1 == self.rope.len_lines();
        let past_end =
            (end.row, end.column) < (row, 0) || (!last_line && (end.row, end.column) == (row, 0));
        if (row, 0) < (start.row, start.column) || past_end {
            return Some(0);
        }
        let Some(node) = self.target(root, query, row) else {
            return Some(0);
        };
        let mut walk = Walk {
            lines: self,
            captures: self.captures(root, query, node),
            row,
            indent: if root.start_byte() == 0 {
                0
            } else {
                signed(self.indent_of(start.row))
            },
            processed: Vec::new(),
        };
        if walk.has("indent.zero", node) {
            return Some(0);
        }
        let mut next = Some(node);
        while let Some(node) = next {
            match walk.visit(node) {
                Step::Up => next = node.parent(),
                Step::Done(columns) => return columns,
            }
        }
        usize::try_from(walk.indent).ok()
    }
}

fn signed(columns: usize) -> isize {
    isize::try_from(columns).unwrap_or(isize::MAX)
}

/// The predicates Neovim adds that Tree-sitter leaves to the caller. A match
/// with one that is not known here is dropped.
fn predicates_hold(query: &Query, found: &tree_sitter::QueryMatch<'_, '_>) -> bool {
    query
        .general_predicates(found.pattern_index)
        .iter()
        .all(|predicate| {
            let Some((QueryPredicateArg::Capture(index), kinds)) = predicate.args.split_first()
            else {
                return false;
            };
            let is_kind = |node: Node<'_>| {
                kinds
                    .iter()
                    .any(|k| matches!(k, QueryPredicateArg::String(s) if &**s == node.kind()))
            };
            found
                .nodes_for_capture_index(*index)
                .all(|node| match predicate.operator.as_ref() {
                    "not-kind-eq?" => !is_kind(node),
                    "not-has-parent?" => !node.parent().is_some_and(is_kind),
                    _ => false,
                })
        })
}

/// What [`Walk::visit`] found at one node.
enum Step {
    /// Go on with the parent.
    Up,
    /// The answer, without looking further.
    Done(Option<usize>),
}

/// The climb from the target node to the root, adding up indent levels.
struct Walk<'a> {
    lines: Lines<'a>,
    captures: Captures,
    row: usize,
    indent: isize,
    /// Start rows that already changed the indent: one change per row.
    processed: Vec<usize>,
}

impl Walk<'_> {
    fn has(&self, name: &str, node: Node<'_>) -> bool {
        self.settings(name, node).is_some()
    }

    fn settings(&self, name: &str, node: Node<'_>) -> Option<&Settings> {
        self.captures.get(name)?.get(&node.id())
    }

    fn visit(&mut self, node: Node<'_>) -> Step {
        let row = self.row;
        let (srow, erow) = (node.start_position().row, node.end_position().row);
        let spans_row = srow < row && row <= erow;
        if !self.has("indent.begin", node) && spans_row {
            if !self.has("indent.align", node) && self.has("indent.auto", node) {
                return Step::Done(None);
            }
            if self.has("indent.ignore", node) {
                return Step::Done(Some(0));
            }
        }
        let width = signed(self.lines.widths.shiftwidth);
        let fresh = !self.processed.contains(&srow);
        let mut changed = false;
        if fresh
            && ((self.has("indent.branch", node) && srow == row)
                || (self.has("indent.dedent", node) && srow != row))
        {
            self.indent -= width;
            changed = true;
        }
        let in_error = fresh && node.parent().is_some_and(|p| p.has_error());
        if fresh
            && let Some(begin) = self.settings("indent.begin", node)
            && (srow != erow || in_error || begin.contains_key("indent.immediate"))
            && (srow != row || begin.contains_key("indent.start_at_same_line"))
        {
            self.indent += width;
            changed = true;
        }
        if in_error && !self.has("indent.align", node) {
            self.promote_align(node);
        }
        if fresh
            && (srow != erow || in_error)
            && srow != row
            && let Some(settings) = self.settings("indent.align", node).cloned()
            && let Some(aligned) = self.align(node, &settings)
        {
            if aligned.absolute {
                return Step::Done(usize::try_from(self.indent).ok());
            }
            changed = true;
        }
        if changed {
            self.processed.push(srow);
        }
        Step::Up
    }

    /// An error node takes the alignment of the first child that has one.
    fn promote_align(&mut self, node: Node<'_>) {
        let mut cursor = node.walk();
        let found = node
            .children(&mut cursor)
            .find_map(|child| self.settings("indent.align", child).cloned());
        if let Some(settings) = found {
            self.captures
                .entry("indent.align".to_owned())
                .or_default()
                .insert(node.id(), settings);
        }
    }

    /// The child `delimiter` of `node`, and whether it ends its line.
    fn delimiter<'t>(&self, node: Node<'t>, delimiter: &str) -> Option<(Node<'t>, bool)> {
        let mut cursor = node.walk();
        let child = node
            .children(&mut cursor)
            .find(|child| child.kind() == delimiter)?;
        let line = self.lines.line(child.start_position().row);
        let after = line.get(child.end_position().column..).unwrap_or_default();
        let last = after
            .chars()
            .all(|c| c.is_whitespace() || delimiter.contains(c));
        Some((child, last))
    }

    /// Applies an `@indent.align` node. `None` when its opening delimiter is
    /// missing, which changes nothing.
    fn align(&mut self, node: Node<'_>, settings: &Settings) -> Option<Aligned> {
        let value = |key: &str| settings.get(key).and_then(Option::as_deref);
        let find = |key: &str| match value(key) {
            Some(delimiter) => self.delimiter(node, delimiter),
            None => Some((node, false)),
        };
        let (open, open_last) = find("indent.open_delimiter")?;
        let close = find("indent.close_delimiter");
        let close_last = close.is_some_and(|(_, last)| last);
        let close_row = close.map(|(node, _)| node.start_position().row);
        let open_row = open.start_position().row;
        let width = signed(self.lines.widths.shiftwidth);
        let closed_above = close_row.is_some_and(|c| c < self.row);
        let mut absolute = false;
        if open_last {
            self.indent += width;
            if close_last && closed_above {
                self.indent = (self.indent - width).max(0);
            }
        } else if close_last && closed_above && close_row != Some(open_row) {
            self.indent = (self.indent - width).max(0);
        } else {
            let increment = value("indent.increment").and_then(|v| v.parse().ok());
            self.indent = signed(open.start_position().column) + increment.unwrap_or(1);
            absolute = true;
        }
        // A last line that would end up level with the next one goes deeper.
        if close_row == Some(self.row)
            && close_row != Some(open_row)
            && settings.contains_key("indent.avoid_last_matching_next")
            && self.indent <= signed(self.lines.indent_of(open_row)) + width
        {
            self.indent += width;
        }
        Some(Aligned { absolute })
    }
}

/// How an `@indent.align` node set the indent.
struct Aligned {
    /// The indent is a column, so parents add nothing to it.
    absolute: bool,
}
