//! Running a query over a part of a file until a deadline.

use std::cell::Cell;
use std::ops::{ControlFlow, Range};
use std::time::Instant;

use ropey::Rope;
use tree_sitter::{
    Node, Query, QueryCapture, QueryCursor, QueryCursorOptions, QueryMatch, StreamingIterator, Tree,
};

/// Calls `each` with the captures of `query` on `bytes`, in the order of the
/// text. Returns the byte up to which it saw them all: the end of `bytes`, or
/// less when `deadline` came first.
pub(super) fn captures_within(
    query: &Query,
    (tree, rope): (&Tree, &Rope),
    bytes: Range<usize>,
    deadline: Instant,
    mut each: impl FnMut(&QueryMatch<'_, '_>, QueryCapture<'_>),
) -> usize {
    let mut cursor = QueryCursor::new();
    cursor.set_byte_range(bytes.clone());
    let text = |node: Node<'_>| {
        rope.byte_slice(node.byte_range())
            .chunks()
            .map(str::as_bytes)
    };
    let stopped = Cell::new(false);
    let mut progress = |_: &tree_sitter::QueryCursorState| {
        if Instant::now() > deadline {
            stopped.set(true);
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    };
    let options = QueryCursorOptions::new().progress_callback(&mut progress);
    let mut captures = cursor.captures_with_options(query, tree.root_node(), text, options);
    let mut reached = bytes.start;
    while let Some((found_by, index)) = captures.next() {
        let capture = found_by.captures()[*index];
        each(found_by, capture);
        // What comes after the deadline may have gaps before it.
        if !stopped.get() {
            reached = reached.max(capture.node.start_byte());
        }
    }
    if stopped.get() {
        reached.min(bytes.end)
    } else {
        bytes.end
    }
}
