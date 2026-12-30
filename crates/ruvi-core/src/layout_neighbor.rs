//! Which window is next to another in a direction.

use crate::editor::WindowId;
use crate::layout::{NavDirection, WindowRect};

/// The best neighbor of window `from` in direction `dir` among `rects`.
#[must_use]
pub(crate) fn neighbor(
    rects: &[WindowRect],
    from: WindowId,
    dir: NavDirection,
) -> Option<WindowId> {
    let cur = rects.iter().find(|r| r.window_id == from)?.rect;

    let cur_right = cur.col.saturating_add(cur.width);
    let cur_bottom = cur.row.saturating_add(cur.height);
    let cur_cx2 = i32::from(cur.col) * 2 + i32::from(cur.width);
    let cur_cy2 = i32::from(cur.row) * 2 + i32::from(cur.height);

    rects
        .iter()
        .filter(|cand| cand.window_id != from)
        .filter_map(|cand| {
            let r = cand.rect;
            let r_right = r.col.saturating_add(r.width);
            let r_bottom = r.row.saturating_add(r.height);
            let (matches, primary_dist, overlap, perp_center_dist) = match dir {
                NavDirection::Left => {
                    let ok = r_right <= cur.col;
                    let dist = cur.col.saturating_sub(r_right);
                    let ov = cur_bottom.min(r_bottom).saturating_sub(cur.row.max(r.row));
                    let cdist = cur_cy2.abs_diff(i32::from(r.row) * 2 + i32::from(r.height));
                    (ok, dist, ov, cdist)
                }
                NavDirection::Right => {
                    let ok = r.col >= cur_right;
                    let dist = r.col.saturating_sub(cur_right);
                    let ov = cur_bottom.min(r_bottom).saturating_sub(cur.row.max(r.row));
                    let cdist = cur_cy2.abs_diff(i32::from(r.row) * 2 + i32::from(r.height));
                    (ok, dist, ov, cdist)
                }
                NavDirection::Up => {
                    let ok = r_bottom <= cur.row;
                    let dist = cur.row.saturating_sub(r_bottom);
                    let ov = cur_right.min(r_right).saturating_sub(cur.col.max(r.col));
                    let cdist = cur_cx2.abs_diff(i32::from(r.col) * 2 + i32::from(r.width));
                    (ok, dist, ov, cdist)
                }
                NavDirection::Down => {
                    let ok = r.row >= cur_bottom;
                    let dist = r.row.saturating_sub(cur_bottom);
                    let ov = cur_right.min(r_right).saturating_sub(cur.col.max(r.col));
                    let cdist = cur_cx2.abs_diff(i32::from(r.col) * 2 + i32::from(r.width));
                    (ok, dist, ov, cdist)
                }
            };
            if !matches {
                return None;
            }
            Some((
                (overlap == 0, primary_dist, perp_center_dist, cand.window_id),
                cand.window_id,
            ))
        })
        .min_by_key(|(key, _)| *key)
        .map(|(_, id)| id)
}
