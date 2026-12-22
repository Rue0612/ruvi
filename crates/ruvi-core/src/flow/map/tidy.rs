//! Tidy tree placement for the map (decision 0031): Reingold and Tilford's
//! tidy tree in Buchheim, Jünger and Leipert's linear-time form of Walker's
//! algorithm, for a tree drawn left to right.
//!
//! Depth runs along the columns and siblings stack in rows, so the
//! algorithm's sibling axis is the row axis. Nodes have their own height
//! (an explanation node grows until its text fits), and the separation of
//! two neighbors in one column is half of each height plus a gap. The
//! result is deterministic: the same tree and sizes give the same rows.

/// Fixed-point units per row, so the midpoints and Walker's even spacing of
/// small subtrees stay exact enough without floating point.
const UNITS_PER_ROW: i64 = 1024;

/// What [`tidy_rows`] places: a tree given by each node's children, in
/// order (top to bottom), with each node's height in rows.
#[derive(Clone, Copy, Debug)]
pub(super) struct TidyTree<'a> {
    /// The children of each node, in the order they are drawn.
    pub(super) children: &'a [Vec<usize>],
    /// The root node.
    pub(super) root: usize,
    /// Height of each node, in rows.
    pub(super) heights: &'a [usize],
    /// Free rows between two neighbors in one column.
    pub(super) gap: usize,
}

/// Buchheim's per-node state.
struct Walker<'a> {
    tree: TidyTree<'a>,
    parent: Vec<Option<usize>>,
    /// 1-based position among the siblings.
    number: Vec<i64>,
    prelim: Vec<i64>,
    modifier: Vec<i64>,
    shift: Vec<i64>,
    change: Vec<i64>,
    thread: Vec<Option<usize>>,
    ancestor: Vec<usize>,
    /// Final center of each node, in fixed-point units.
    center: Vec<i64>,
}

/// The first row of every node, so that a node never overlaps a neighbor
/// in its column and a parent sits centered beside its children. Nodes the
/// root does not reach get row 0. The topmost node starts at row 0.
#[must_use]
pub(super) fn tidy_rows(tree: TidyTree<'_>, depths: &[usize]) -> Vec<usize> {
    let n = tree.children.len();
    if n == 0 || tree.root >= n {
        return vec![0; n];
    }
    let mut walker = Walker::new(tree);
    walker.first_walk(tree.root);
    walker.second_walk(tree.root, 0);
    snap_to_rows(&walker.center, tree.heights, depths, tree.gap)
}

impl<'a> Walker<'a> {
    fn new(tree: TidyTree<'a>) -> Self {
        let n = tree.children.len();
        let mut parent = vec![None; n];
        let mut number = vec![1; n];
        for (v, kids) in tree.children.iter().enumerate() {
            for (i, &w) in kids.iter().enumerate() {
                parent[w] = Some(v);
                number[w] = i64::try_from(i).unwrap_or(i64::MAX) + 1;
            }
        }
        Self {
            tree,
            parent,
            number,
            prelim: vec![0; n],
            modifier: vec![0; n],
            shift: vec![0; n],
            change: vec![0; n],
            thread: vec![None; n],
            ancestor: (0..n).collect(),
            center: vec![0; n],
        }
    }

    /// Fixed-point separation of the centers of two neighbors in a column.
    fn distance(&self, upper: usize, lower: usize) -> i64 {
        let heights = self.tree.heights[upper] + self.tree.heights[lower];
        let units = |rows: usize| i64::try_from(rows).unwrap_or(i64::MAX / 4) * UNITS_PER_ROW;
        units(heights) / 2 + units(self.tree.gap)
    }

    fn upper_sibling(&self, v: usize) -> Option<usize> {
        let parent = self.parent[v]?;
        let kids = &self.tree.children[parent];
        let at = kids.iter().position(|&w| w == v)?;
        at.checked_sub(1).map(|i| kids[i])
    }

    fn topmost_sibling(&self, v: usize) -> usize {
        self.parent[v].map_or(v, |p| self.tree.children[p][0])
    }

    fn next_top(&self, v: usize) -> Option<usize> {
        self.tree.children[v].first().copied().or(self.thread[v])
    }

    fn next_bottom(&self, v: usize) -> Option<usize> {
        self.tree.children[v].last().copied().or(self.thread[v])
    }

    fn first_walk(&mut self, v: usize) {
        let upper = self.upper_sibling(v);
        let kids = self.tree.children[v].clone();
        if kids.is_empty() {
            self.prelim[v] = upper.map_or(0, |w| self.prelim[w] + self.distance(w, v));
            return;
        }
        let mut default_ancestor = kids[0];
        for &w in &kids {
            self.first_walk(w);
            default_ancestor = self.apportion(w, default_ancestor);
        }
        self.execute_shifts(v);
        let midpoint = i64::midpoint(self.prelim[kids[0]], self.prelim[kids[kids.len() - 1]]);
        if let Some(w) = upper {
            self.prelim[v] = self.prelim[w] + self.distance(w, v);
            self.modifier[v] = self.prelim[v] - midpoint;
        } else {
            self.prelim[v] = midpoint;
        }
    }

    /// Pushes the subtree of `v` down until it clears the subtrees above
    /// it, and spreads the move over the small subtrees in between.
    fn apportion(&mut self, v: usize, mut default_ancestor: usize) -> usize {
        let Some(upper) = self.upper_sibling(v) else {
            return default_ancestor;
        };
        let (mut in_low, mut out_low) = (v, v);
        let mut in_up = upper;
        let mut out_up = self.topmost_sibling(v);
        let mut s_in_low = self.modifier[in_low];
        let mut s_out_low = self.modifier[out_low];
        let mut s_in_up = self.modifier[in_up];
        let mut s_out_up = self.modifier[out_up];
        while let (Some(next_in_up), Some(next_in_low)) =
            (self.next_bottom(in_up), self.next_top(in_low))
        {
            in_up = next_in_up;
            in_low = next_in_low;
            out_up = self.next_top(out_up).unwrap_or(out_up);
            out_low = self.next_bottom(out_low).unwrap_or(out_low);
            self.ancestor[out_low] = v;
            let shift = (self.prelim[in_up] + s_in_up) - (self.prelim[in_low] + s_in_low)
                + self.distance(in_up, in_low);
            if shift > 0 {
                let from = self.ancestor_of(in_up, v, default_ancestor);
                self.move_subtree(from, v, shift);
                s_in_low += shift;
                s_out_low += shift;
            }
            s_in_up += self.modifier[in_up];
            s_in_low += self.modifier[in_low];
            s_out_up += self.modifier[out_up];
            s_out_low += self.modifier[out_low];
        }
        if let Some(next) = self.next_bottom(in_up)
            && self.next_bottom(out_low).is_none()
        {
            self.thread[out_low] = Some(next);
            self.modifier[out_low] += s_in_up - s_out_low;
        }
        if let Some(next) = self.next_top(in_low)
            && self.next_top(out_up).is_none()
        {
            self.thread[out_up] = Some(next);
            self.modifier[out_up] += s_in_low - s_out_up;
            default_ancestor = v;
        }
        default_ancestor
    }

    fn ancestor_of(&self, in_up: usize, v: usize, default_ancestor: usize) -> usize {
        let candidate = self.ancestor[in_up];
        if self.parent[candidate] == self.parent[v] {
            candidate
        } else {
            default_ancestor
        }
    }

    /// Moves the subtree of `to` down by `shift` and records the share of
    /// the move each subtree between `from` and `to` gets.
    fn move_subtree(&mut self, from: usize, to: usize, shift: i64) {
        let subtrees = (self.number[to] - self.number[from]).max(1);
        let share = shift / subtrees;
        self.change[to] -= share;
        self.shift[to] += shift;
        self.change[from] += share;
        // What integer division left over stays with `from`, so the
        // siblings above it do not move.
        self.shift[from] -= shift - share * subtrees;
        self.prelim[to] += shift;
        self.modifier[to] += shift;
    }

    fn execute_shifts(&mut self, v: usize) {
        let (mut shift, mut change) = (0, 0);
        for &w in self.tree.children[v].iter().rev() {
            self.prelim[w] += shift;
            self.modifier[w] += shift;
            change += self.change[w];
            shift += self.shift[w] + change;
        }
    }

    fn second_walk(&mut self, v: usize, offset: i64) {
        self.center[v] = self.prelim[v] + offset;
        let next = offset + self.modifier[v];
        for i in 0..self.tree.children[v].len() {
            let w = self.tree.children[v][i];
            self.second_walk(w, next);
        }
    }
}

/// Turns fixed-point centers into first rows, column by column, keeping
/// the order of the centers and at least `gap` free rows between
/// neighbors, then moves everything so the topmost row is 0.
fn snap_to_rows(center: &[i64], heights: &[usize], depths: &[usize], gap: usize) -> Vec<usize> {
    let n = center.len();
    let tops: Vec<i64> = (0..n)
        .map(|v| {
            let half = i64::try_from(heights[v]).unwrap_or(0) * UNITS_PER_ROW / 2;
            (center[v] - half).div_euclid(UNITS_PER_ROW)
        })
        .collect();
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by_key(|&v| (depths.get(v).copied().unwrap_or(0), center[v], v));
    let mut snapped = tops.clone();
    let mut previous: Option<(usize, i64)> = None;
    for &v in &order {
        let depth = depths.get(v).copied().unwrap_or(0);
        if let Some((prev_depth, free_from)) = previous
            && prev_depth == depth
        {
            snapped[v] = snapped[v].max(free_from);
        }
        let end = snapped[v] + i64::try_from(heights[v] + gap).unwrap_or(0);
        previous = Some((depth, end));
    }
    let top = snapped.iter().copied().min().unwrap_or(0);
    snapped
        .iter()
        .map(|&row| usize::try_from(row - top).unwrap_or(0))
        .collect()
}

#[cfg(test)]
#[path = "tidy_tests.rs"]
mod tests;
