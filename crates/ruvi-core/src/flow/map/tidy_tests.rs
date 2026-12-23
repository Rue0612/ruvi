//! Tests of the tidy tree placement: no overlaps in a column, parents
//! centered beside their children, order kept, and a growing node moving
//! its neighbors only as far as needed.

use proptest::prelude::*;

use super::{TidyTree, tidy_rows};

fn depths_of(children: &[Vec<usize>], root: usize) -> Vec<usize> {
    let mut depths = vec![0; children.len()];
    let mut stack = vec![root];
    while let Some(v) = stack.pop() {
        for &w in &children[v] {
            depths[w] = depths[v] + 1;
            stack.push(w);
        }
    }
    depths
}

fn place(children: &[Vec<usize>], heights: &[usize], gap: usize) -> Vec<usize> {
    let tree = TidyTree {
        children,
        root: 0,
        heights,
        gap,
    };
    tidy_rows(tree, &depths_of(children, 0))
}

/// Pairs of nodes in one column that overlap or sit closer than `gap`.
fn crowded(children: &[Vec<usize>], heights: &[usize], gap: usize, rows: &[usize]) -> bool {
    let depths = depths_of(children, 0);
    (0..rows.len()).any(|a| {
        (0..rows.len()).any(|b| {
            a != b
                && depths[a] == depths[b]
                && rows[a] <= rows[b]
                && rows[b] < rows[a] + heights[a] + gap
        })
    })
}

/// A lone node starts at the top.
#[test]
fn a_single_node_sits_at_row_zero() {
    assert_eq!(place(&[vec![]], &[1], 1), vec![0]);
}

/// Siblings stack in their order, `gap` rows apart, and the parent sits
/// centered beside them, as in the approved stills.
#[test]
fn siblings_stack_in_order_with_the_parent_centered() {
    let children = vec![vec![1, 2, 3], vec![], vec![], vec![]];
    let rows = place(&children, &[1, 1, 1, 1], 1);
    assert_eq!(rows[1..], [0, 2, 4]);
    assert_eq!(rows[0], 2, "the parent is level with the middle child");
}

/// Cousins in one column never overlap, whatever their heights.
#[test]
fn cousins_do_not_overlap() {
    // 0 -> (1 -> 3, 4), (2 -> 5)
    let children = vec![vec![1, 2], vec![3, 4], vec![5], vec![], vec![], vec![]];
    let heights = [1, 1, 1, 3, 4, 2];
    let rows = place(&children, &heights, 1);
    assert!(!crowded(&children, &heights, 1, &rows), "{rows:?}");
}

/// When an explanation node grows, the nodes below it move down only as far
/// as the growth needs and keep their order, so the user still finds them
/// where they were relative to each other (decision 0031 amendment).
#[test]
fn a_growing_node_pushes_its_neighbors_only_as_needed() {
    let children = vec![vec![1, 2, 3], vec![], vec![], vec![]];
    let before = place(&children, &[1, 1, 1, 1], 1);
    let after = place(&children, &[1, 1, 5, 1], 1);
    assert!(after[1] < after[2] && after[2] < after[3], "order kept");
    let moved = (after[3] - after[1]) - (before[3] - before[1]);
    assert_eq!(moved, 4, "the gap below grows by the growth, no more");
}

/// The same tree gives the same rows every time.
#[test]
fn the_placement_is_deterministic() {
    let children = vec![
        vec![1, 2],
        vec![3, 4, 5],
        vec![6],
        vec![],
        vec![],
        vec![],
        vec![],
    ];
    let heights = [1, 2, 1, 1, 3, 1, 2];
    assert_eq!(place(&children, &heights, 1), place(&children, &heights, 1));
}

/// Random trees: a tree with `n` nodes where each node's parent is an
/// earlier node.
fn random_tree() -> impl Strategy<Value = (Vec<Vec<usize>>, Vec<usize>)> {
    (1usize..40)
        .prop_flat_map(|n| {
            (
                proptest::collection::vec(any::<prop::sample::Index>(), n - 1),
                proptest::collection::vec(1usize..6, n),
            )
        })
        .prop_map(|(parents, heights)| {
            let mut children = vec![Vec::new(); heights.len()];
            for (i, parent) in parents.iter().enumerate() {
                children[parent.index(i + 1)].push(i + 1);
            }
            (children, heights)
        })
}

proptest! {
    /// No two nodes of one column ever overlap or touch, and siblings keep
    /// their order from top to bottom.
    #[test]
    fn random_trees_are_tidy((children, heights) in random_tree()) {
        let rows = place(&children, &heights, 1);
        prop_assert!(!crowded(&children, &heights, 1, &rows), "{:?}", rows);
        for kids in &children {
            for pair in kids.windows(2) {
                prop_assert!(rows[pair[0]] < rows[pair[1]]);
            }
        }
    }
}
