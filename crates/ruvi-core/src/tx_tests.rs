//! Tests for [`super`] (`tx.rs`).

use proptest::prelude::*;
use ropey::Rope;

use super::*;

#[test]
fn rejects_invalid_bounds_overlap_and_mid_codepoint() {
    let mut rope = Rope::from_str("a🦀b\n");
    // '🦀' occupies bytes 1..5
    assert_eq!(
        ChangeSet::from_edits(vec![Edit::new(ByteIdx(2), ByteIdx(3), "x")], &rope),
        Err(TxError::InvalidCharBoundary { offset: 2 })
    );
    assert_eq!(
        ChangeSet::from_edits(vec![Edit::new(ByteIdx(1), ByteIdx(4), "x")], &rope),
        Err(TxError::InvalidCharBoundary { offset: 4 })
    );
    assert_eq!(
        ChangeSet::from_edits(vec![Edit::new(ByteIdx(0), ByteIdx(100), "x")], &rope),
        Err(TxError::OutOfBounds {
            offset: 100,
            len: 7
        })
    );
    assert_eq!(
        ChangeSet::from_edits(vec![Edit::new(ByteIdx(5), ByteIdx(1), "x")], &rope),
        Err(TxError::InvalidRange { start: 5, end: 1 })
    );
    assert_eq!(
        ChangeSet::from_edits(
            vec![
                Edit::new(ByteIdx(1), ByteIdx(5), "x"),
                Edit::new(ByteIdx(4), ByteIdx(6), "y"),
            ],
            &rope,
        ),
        Err(TxError::UnsortedOrOverlapping {
            prev_end: 5,
            next_start: 4,
        })
    );

    // Failing apply leaves rope completely untouched
    let bad_tx = Transaction::new(
        ChangeSet::from_sorted_edits(vec![Edit::new(ByteIdx(2), ByteIdx(5), "x")]).unwrap(),
        None,
        None,
        None,
        TxOrigin::User,
    );
    assert!(bad_tx.apply(&mut rope).is_err());
    assert_eq!(rope.to_string(), "a🦀b\n");
}

#[test]
fn multi_edit_input_edits_and_invert() {
    let mut rope = Rope::from_str("hello\nworld\nfoo");
    // Replace "hello" (0..5) -> "hi", replace "foo" (12..15) -> "foobar\nbaz"
    let cs = ChangeSet::from_edits(
        vec![
            Edit::new(ByteIdx(0), ByteIdx(5), "hi"),
            Edit::new(ByteIdx(12), ByteIdx(15), "foobar\nbaz"),
        ],
        &rope,
    )
    .unwrap();
    let tx = Transaction::new(
        cs,
        Some(CharIdx(0)),
        Some(CharIdx(19)),
        None,
        TxOrigin::User,
    );
    let pre = rope.clone();
    let inv = tx.invert(&pre).unwrap();
    let input_edits = tx.apply(&mut rope).unwrap();

    assert_eq!(rope.to_string(), "hi\nworld\nfoobar\nbaz");
    assert_eq!(input_edits.len(), 2);
    // Edit 0: (0..5 -> 0..2), line 0 col 0..5 -> 0..2
    assert_eq!(input_edits[0].start_byte, 0);
    assert_eq!(input_edits[0].old_end_byte, 5);
    assert_eq!(input_edits[0].new_end_byte, 2);
    assert_eq!(input_edits[0].start_position, TextPoint::new(0, 0));
    assert_eq!(input_edits[0].old_end_position, TextPoint::new(0, 5));
    assert_eq!(input_edits[0].new_end_position, TextPoint::new(0, 2));

    // Edit 1 in post-edit-0 frame: shifted by -3 => 9..12 -> 9..19, row 2 col 0..3 -> row 3 col 3
    assert_eq!(input_edits[1].start_byte, 9);
    assert_eq!(input_edits[1].old_end_byte, 12);
    assert_eq!(input_edits[1].new_end_byte, 19);
    assert_eq!(input_edits[1].start_position, TextPoint::new(2, 0));
    assert_eq!(input_edits[1].old_end_position, TextPoint::new(2, 3));
    assert_eq!(input_edits[1].new_end_position, TextPoint::new(3, 3));

    inv.apply(&mut rope).unwrap();
    assert_eq!(rope.to_string(), pre.to_string());
    assert_eq!(inv.cursor_before, Some(CharIdx(19)));
    assert_eq!(inv.cursor_after, Some(CharIdx(0)));
}

#[cfg(feature = "treesitter")]
#[test]
fn converts_to_tree_sitter_input_edit() {
    let ie = InputEdit {
        start_byte: 2,
        old_end_byte: 5,
        new_end_byte: 9,
        start_position: TextPoint::new(0, 2),
        old_end_position: TextPoint::new(0, 5),
        new_end_position: TextPoint::new(1, 3),
    };
    let ts_ie: tree_sitter::InputEdit = ie.into();
    assert_eq!(ts_ie.start_byte, 2);
    assert_eq!(ts_ie.old_end_byte, 5);
    assert_eq!(ts_ie.new_end_byte, 9);
    assert_eq!(
        ts_ie.start_position,
        tree_sitter::Point { row: 0, column: 2 }
    );
    assert_eq!(
        ts_ie.old_end_position,
        tree_sitter::Point { row: 0, column: 5 }
    );
    assert_eq!(
        ts_ie.new_end_position,
        tree_sitter::Point { row: 1, column: 3 }
    );
}

fn arb_text_and_edits() -> impl Strategy<Value = (String, Vec<(usize, usize, String)>)> {
    "\\PC{0,80}".prop_flat_map(|s| {
        let boundaries: Vec<usize> = s
            .char_indices()
            .map(|(i, _)| i)
            .chain(std::iter::once(s.len()))
            .collect();
        let count = boundaries.len();
        let edits_strat = prop::collection::vec((0..count, 0..count, "\\PC{0,12}"), 0..6);
        (Just(s), Just(boundaries), edits_strat).prop_map(|(s, b, raw)| {
            let mut pairs: Vec<(usize, usize, String)> = raw
                .into_iter()
                .map(|(i, j, rep)| {
                    let (lo, hi) = if i <= j { (b[i], b[j]) } else { (b[j], b[i]) };
                    (lo, hi, rep)
                })
                .collect();
            pairs.sort_by_key(|(start, end, _)| (*start, *end));
            // Filter to strictly non-overlapping sorted edits
            let mut filtered = Vec::new();
            let mut prev_end = 0usize;
            for (start, end, rep) in pairs {
                if start >= prev_end {
                    prev_end = end;
                    filtered.push((start, end, rep));
                }
            }
            (s, filtered)
        })
    })
}

#[test]
fn map_offset_follows_gravity_at_edit_boundaries() {
    let rope = Rope::from_str("hello world");
    // Replace "hello" with "hi" and insert "!" at the end.
    let cs = ChangeSet::from_edits(
        vec![
            Edit::new(ByteIdx(0), ByteIdx(5), "hi"),
            Edit::new(ByteIdx(11), ByteIdx(11), "!"),
        ],
        &rope,
    )
    .unwrap();
    let map = |pos, gravity| cs.map_offset(ByteIdx(pos), gravity).0;

    // Before, inside and after the replacement.
    assert_eq!(map(0, Gravity::Left), 0);
    assert_eq!(map(0, Gravity::Right), 0);
    assert_eq!(map(3, Gravity::Left), 0);
    assert_eq!(map(3, Gravity::Right), 2);
    assert_eq!(map(5, Gravity::Left), 2);
    // Untouched text shifts by the replacement's delta (-3).
    assert_eq!(map(6, Gravity::Left), 3);
    // Pure insertion at the anchor: gravity picks the side.
    assert_eq!(map(11, Gravity::Left), 8);
    assert_eq!(map(11, Gravity::Right), 9);
}

#[test]
fn map_offset_of_empty_change_set_is_identity() {
    let cs = ChangeSet::empty();
    assert_eq!(cs.map_offset(ByteIdx(7), Gravity::Right), ByteIdx(7));
}

/// Builds a validated change set and its post-edit text.
fn change_set_and_post_text(
    text: &str,
    raw_edits: Vec<(usize, usize, String)>,
) -> (ChangeSet, String) {
    let rope = Rope::from_str(text);
    let edits = raw_edits
        .into_iter()
        .map(|(s, e, rep)| Edit::new(ByteIdx(s), ByteIdx(e), rep))
        .collect();
    let cs = ChangeSet::from_edits(edits, &rope).unwrap();
    let mut post = rope;
    apply_changeset_unchecked(&mut post, &cs);
    (cs, post.to_string())
}

proptest! {
    #[test]
    fn prop_map_offset_keeps_untouched_text_order_and_bounds(
        (text, raw_edits) in arb_text_and_edits(),
        right in any::<bool>(),
    ) {
        let (cs, post) = change_set_and_post_text(&text, raw_edits);
        let gravity = if right { Gravity::Right } else { Gravity::Left };
        let boundaries: Vec<usize> = text
            .char_indices()
            .map(|(i, _)| i)
            .chain(std::iter::once(text.len()))
            .collect();

        let mut prev = 0usize;
        for &pos in &boundaries {
            let mapped = cs.map_offset(ByteIdx(pos), gravity).0;
            // Stays in bounds, on a char boundary, and in order.
            prop_assert!(mapped <= post.len());
            prop_assert!(post.is_char_boundary(mapped));
            prop_assert!(mapped >= prev);
            prev = mapped;

            // A position no edit touches still points at the same text.
            let touched = cs
                .edits()
                .iter()
                .filter(|e| !e.is_no_op())
                .any(|e| e.start.0 <= pos && pos <= e.old_end.0);
            if !touched {
                let next_edit = cs
                    .edits()
                    .iter()
                    .filter(|e| !e.is_no_op())
                    .map(|e| e.start.0)
                    .find(|&start| start > pos)
                    .unwrap_or(text.len());
                let untouched = &text[pos..next_edit];
                prop_assert!(post[mapped..].starts_with(untouched));
            }
        }
    }

    #[test]
    fn prop_map_offset_sends_edit_ends_to_replacement_ends(
        (text, raw_edits) in arb_text_and_edits(),
    ) {
        let (cs, post) = change_set_and_post_text(&text, raw_edits);
        let edits: Vec<&Edit> = cs.edits().iter().filter(|e| !e.is_no_op()).collect();
        for (i, edit) in edits.iter().enumerate() {
            // Edits that touch a neighbour share a boundary byte, which maps
            // to one side of both replacements; only isolated edits apply.
            let touches_next = edits.get(i + 1).is_some_and(|next| next.start == edit.old_end);
            let touches_prev = i > 0 && edits[i - 1].old_end == edit.start;
            if touches_next || touches_prev {
                continue;
            }
            let start = cs.map_offset(edit.start, Gravity::Left).0;
            let end = cs.map_offset(edit.old_end, Gravity::Right).0;
            prop_assert_eq!(&post[start..end], edit.replacement.as_str());
        }
    }
}

proptest! {
    #[test]
    fn prop_transaction_invert_roundtrip_and_sequential_input_edits(
        (text, raw_edits) in arb_text_and_edits(),
        c_before in 0usize..100,
        c_after in 0usize..100,
    ) {
        let pre_rope = Rope::from_str(&text);
        let edits: Vec<Edit> = raw_edits
            .into_iter()
            .map(|(s, e, rep)| Edit::new(ByteIdx(s), ByteIdx(e), rep))
            .collect();
        let cs = ChangeSet::from_edits(edits, &pre_rope).unwrap();
        let tx = Transaction::new(
            cs,
            Some(CharIdx(c_before)),
            Some(CharIdx(c_after)),
            None,
            TxOrigin::User,
        );

        let inv = tx.invert(&pre_rope).unwrap();
        let input_edits = tx.compute_input_edits(&pre_rope);

        // Apply transaction to working rope
        let mut post_rope = pre_rope.clone();
        let applied_edits = tx.apply(&mut post_rope).unwrap();
        prop_assert_eq!(&input_edits, &applied_edits);

        // Verify sequential InputEdits reproduce identical post_rope when applied one by one
        let mut seq_rope = pre_rope.clone();
        let mut non_noop_replacements: Vec<&str> = tx
            .changes
            .edits()
            .iter()
            .filter(|e| !e.is_no_op())
            .map(|e| e.replacement.as_str())
            .collect();
        prop_assert_eq!(input_edits.len(), non_noop_replacements.len());

        for (ie, rep) in input_edits.iter().zip(non_noop_replacements.drain(..)) {
            prop_assert_eq!(byte_to_text_point(&seq_rope, ie.start_byte), ie.start_position);
            prop_assert_eq!(byte_to_text_point(&seq_rope, ie.old_end_byte), ie.old_end_position);

            let sc = seq_rope.byte_to_char(ie.start_byte);
            let ec = seq_rope.byte_to_char(ie.old_end_byte);
            seq_rope.remove(sc..ec);
            seq_rope.insert(sc, rep);

            prop_assert_eq!(ie.new_end_byte, ie.start_byte + rep.len());
            prop_assert_eq!(byte_to_text_point(&seq_rope, ie.new_end_byte), ie.new_end_position);
        }
        prop_assert_eq!(seq_rope.to_string(), post_rope.to_string());

        // Invert restores exact pre-image and swaps cursors
        prop_assert_eq!(inv.cursor_before, Some(CharIdx(c_after)));
        prop_assert_eq!(inv.cursor_after, Some(CharIdx(c_before)));
        let mut restored = post_rope.clone();
        inv.apply(&mut restored).unwrap();
        prop_assert_eq!(restored.to_string(), pre_rope.to_string());
    }
}
