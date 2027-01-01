//! The map of a flow that has paths (decision 0093), in two columns: on the
//! left when something happens, and on the right what happens then, step by
//! step. What the flow is about is the last row on the left.

use super::super::paths::{FlowPath, FlowPaths};
use super::super::session::FlowSession;
use super::super::types::FlowStyle;
use super::nav::MapDirection;
use super::path_steps::{Column, Drawing};
use super::place::{BOX_FRAME_CELLS, Density, grow};
use super::wrap::width;
use super::{GROUP_ID_PREFIX, MapBox, MapLayout, MapSizes, MapView, MapZoom};
use crate::flow::{FlowLayout, FlowSpan};

/// Empty columns between the two columns.
const COLUMN_GAP: usize = 3;
/// The narrowest that the left column is, in cells.
const LIST_CELLS: usize = 33;
/// Rows from a heading to what is under it, and from a list to the next
/// heading.
const HEADING_ROWS: usize = 2;
/// Rows from one path to the next.
const LIST_ROWS: usize = 2;

/// Over the starts, and over the steps of one.
const WHEN: &str = "When";
const THEN: &str = "Then";
/// Over the groups, and over what is in one.
const OTHERS: &str = "The other changes";
const CHANGES: &str = "What changes";

/// What is selected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Place {
    Whole,
    Path(usize),
    Step(usize, usize),
}

impl Place {
    fn of(session: &FlowSession, paths: &FlowPaths, view: &MapView) -> Self {
        let id = view.selected.as_deref().unwrap_or(&session.active_node);
        if let Some(label) = id.strip_prefix(GROUP_ID_PREFIX) {
            let at = paths.paths.iter().position(|path| path.label == label);
            return at.map_or(Self::Whole, Self::Path);
        }
        let place = paths.place_of(id);
        place.map_or(Self::Whole, |(path, step)| Self::Step(path, step))
    }

    /// The path whose steps show.
    const fn path(self) -> Option<usize> {
        match self {
            Self::Whole => None,
            Self::Path(path) | Self::Step(path, _) => Some(path),
        }
    }
}

fn path_id(path: &FlowPath) -> String {
    format!("{GROUP_ID_PREFIX}{}", path.label)
}

/// Where `direction` leads from the selected box: a box, or nowhere.
pub(super) fn toward(
    session: &FlowSession,
    paths: &FlowPaths,
    view: &MapView,
    direction: MapDirection,
) -> Option<String> {
    let place = Place::of(session, paths, view);
    let path_at = |at: usize| paths.paths.get(at).map(path_id);
    let step_at = |path: usize, step: usize| {
        let step = paths.paths.get(path)?.steps.get(step)?;
        step.nodes.first().cloned()
    };
    let first = || session.nodes.first().map(|node| node.id.clone());
    match (place, direction) {
        // What the flow is about is the last row of the list.
        (Place::Whole, MapDirection::Up) => path_at(paths.paths.len().checked_sub(1)?),
        // It is selected when the map opens, so down goes to the first path.
        (Place::Whole, MapDirection::Down) => path_at(0),
        (Place::Whole, _) | (Place::Path(_), MapDirection::Left) => None,
        (Place::Path(at), MapDirection::Up) => at.checked_sub(1).and_then(path_at),
        (Place::Path(at), MapDirection::Down) => path_at(at + 1).or_else(first),
        // Zoomed out, the steps don't show.
        (Place::Path(_), MapDirection::Right) if view.zoom == MapZoom::Groups => None,
        (Place::Path(at), MapDirection::Right) => step_at(at, 0),
        (Place::Step(path, _), MapDirection::Left) => path_at(path),
        (Place::Step(..), MapDirection::Right) => None,
        (Place::Step(path, at), MapDirection::Up) => {
            at.checked_sub(1).and_then(|at| step_at(path, at))
        }
        (Place::Step(path, at), MapDirection::Down) => step_at(path, at + 1),
    }
}

/// The first node of the selected path, when a path is selected.
pub(super) fn first_in(session: &FlowSession, view: &MapView) -> Option<String> {
    let paths = session.paths.as_ref()?;
    let Place::Path(at) = Place::of(session, paths, view) else {
        return None;
    };
    paths.paths[at].steps.first()?.nodes.first().cloned()
}

/// Lays the map of `session`, which has paths, out as `view` shows it. A
/// minimap has only the steps.
pub(super) fn layout(
    session: &FlowSession,
    view: &MapView,
    sizes: MapSizes,
    density: Density,
) -> MapLayout {
    let (Some(paths), Some(about)) = (&session.paths, session.nodes.first()) else {
        return MapLayout::default();
    };
    let place = Place::of(session, paths, view);
    let drawing = Drawing {
        session,
        selected: view.selected.as_deref().unwrap_or(&session.active_node),
        says_more: view.zoom == MapZoom::Part,
        is_mini: density == Density::Mini,
    };
    let open = place.path().and_then(|at| Some((at, paths.paths.get(at)?)));
    if drawing.is_mini {
        let open = open.or_else(|| paths.paths.first().map(|path| (0, path)));
        let column = open.map(|open| drawing.steps(open, place, 0));
        return column.unwrap_or_default().into_map(sizes);
    }
    let top = over_rows(paths);
    let (mut boxes, rows) = drawing.list(paths, &about.title, place, top);
    let list = boxes.iter().map(|b| b.x + b.width).max().unwrap_or(0);
    let left = list + COLUMN_GAP;
    let mut column = Column::default();
    if view.zoom != MapZoom::Groups {
        let room = sizes.view.0.saturating_sub(left);
        // Of all the paths, so that going from one to another moves nothing.
        let needs = paths.paths.iter().map(|path| drawing.cells_of(path)).max();
        let cells = room.min(sizes.textwidth).max(needs.unwrap_or(0));
        let heading = match open {
            Some((_, path)) if path.is_start => THEN,
            Some(_) => CHANGES,
            None => &about.title,
        };
        if let Some(open) = open {
            column = drawing.steps(open, place, cells);
        } else if drawing.says_more {
            column.boxes.push(text_box(&about.body, cells));
            column.height = column.boxes[0].height;
        }
        column.shift(left, top + HEADING_ROWS);
        boxes.push(heading_box(heading, (left, top), FlowStyle::Default));
    }
    boxes.extend(column.boxes);
    let right = boxes.iter().map(|b| b.x + b.width).max().unwrap_or(0);
    let joints = column.joints.iter();
    let right = joints.map(Column::end_of).fold(right, usize::max);
    let bottom = rows.max(top + HEADING_ROWS + column.height);
    boxes.extend(over(paths, right));
    MapLayout {
        joints: column.joints,
        width: boxes.iter().map(|b| b.x + b.width).fold(right, usize::max),
        // As high as the view: a box that grows moves nothing above it.
        height: bottom.max(sizes.view.1),
        boxes,
        shape: FlowLayout::Tree,
        line_detour: sizes.line_detour,
        ..MapLayout::default()
    }
}

/// Rows that what is over the map takes.
fn over_rows(paths: &FlowPaths) -> usize {
    let (left, right) = &paths.over;
    if left.text.is_empty() && right.text.is_empty() {
        0
    } else {
        HEADING_ROWS
    }
}

/// What is over the map, which ends at column `right`. Without room for both
/// on one row, the second is under the first.
fn over(paths: &FlowPaths, right: usize) -> impl Iterator<Item = MapBox> {
    let (first, second) = &paths.over;
    let start = right.saturating_sub(width(&second.text) + 1);
    let at = if start > width(&first.text) + COLUMN_GAP {
        (start, 0)
    } else {
        (0, 1)
    };
    let all = [(first, (0, 0)), (second, at)].into_iter();
    all.filter(|(span, _)| !span.text.is_empty())
        .map(|(span, at)| heading_box(&span.text, at, span.style))
}

/// Words with no box around them.
fn heading_box(text: &str, (x, y): (usize, usize), style: FlowStyle) -> MapBox {
    MapBox {
        title: text.to_owned(),
        x,
        y,
        width: width(text) + 1,
        style,
        is_label: true,
        ..MapBox::row(String::new())
    }
}

/// `text` on its own, wrapped at `cells`.
fn text_box(text: &str, cells: usize) -> MapBox {
    let mut b = heading_box("", (0, 0), FlowStyle::Default);
    b.height = 0;
    grow(&mut b, text, cells.saturating_sub(BOX_FRAME_CELLS));
    b.width = cells;
    b
}

impl Drawing<'_> {
    /// The left column from row `top`, and the rows it takes with what is
    /// over it: the starts, the groups, and `about`.
    fn list(
        self,
        paths: &FlowPaths,
        about: &str,
        place: Place,
        top: usize,
    ) -> (Vec<MapBox>, usize) {
        let all = || paths.paths.iter().enumerate();
        let rows = |is_start: bool| {
            let rows = all().filter(move |(_, path)| path.is_start == is_start);
            rows.map(|(at, path)| self.path_row((at, path), place))
        };
        let first = self.session.nodes.first().map_or("", |node| &node.id);
        let about = MapBox {
            title: about.to_owned(),
            width: width(about) + BOX_FRAME_CELLS,
            selected: place == Place::Whole,
            ..MapBox::row(first.to_owned())
        };
        let starts: Vec<MapBox> = rows(true).collect();
        let others: Vec<MapBox> = rows(false).chain([about]).collect();
        let (mut boxes, mut y) = (Vec::new(), top);
        for (heading, style, list) in [
            (WHEN, FlowStyle::Default, starts),
            (OTHERS, FlowStyle::Muted, others),
        ] {
            if list.is_empty() {
                continue;
            }
            if y > top {
                y += 1;
            }
            boxes.push(heading_box(heading, (0, y), style));
            y += HEADING_ROWS;
            for b in list {
                boxes.push(MapBox { y, ..b });
                y += LIST_ROWS;
            }
        }
        let widest = boxes.iter().map(|b| b.width).max().unwrap_or(0);
        for b in boxes.iter_mut().filter(|b| !b.is_label) {
            b.width = widest.max(LIST_CELLS);
        }
        (boxes, y)
    }

    /// The row of `path` on the left: how many of its steps have an answer,
    /// and whether one of them can run.
    fn path_row(self, (at, path): (usize, &FlowPath), place: Place) -> MapBox {
        let waits = path.steps.iter().any(|step| self.waits(step));
        let (sign, style) = if waits {
            ("▲ ", FlowStyle::Warn)
        } else {
            ("", FlowStyle::Muted)
        };
        let asks: Vec<_> = path.steps.iter().filter(|step| !step.only_tells).collect();
        let done = asks.iter().filter(|step| self.is_answered(step));
        let count = match asks.len() {
            0 => String::new(),
            steps => format!("{sign}{} of {steps}", done.count()),
        };
        // The steps on the right are those of this one.
        let is_open = place.path() == Some(at);
        let open = if is_open { " ▸" } else { "  " };
        let end = [(count, style), (open.to_owned(), FlowStyle::Muted)];
        let end = end.map(|(text, style)| FlowSpan {
            text,
            style,
            ..FlowSpan::default()
        });
        let cells: usize = end.iter().map(|span| width(&span.text)).sum();
        MapBox {
            title: path.label.clone(),
            width: width(&path.label) + 1 + cells + BOX_FRAME_CELLS,
            row_end: Some(end.to_vec()),
            style: path.style,
            selected: place == Place::Path(at),
            dimmed: path.steps.iter().all(|step| self.is_dimmed(step)),
            kind: Self::kind_of(path),
            ..MapBox::row(path_id(path))
        }
    }
}

#[cfg(test)]
#[path = "paths_tests.rs"]
mod tests;
