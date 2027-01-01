//! The map of a flow that has paths (decision 0093): what the flow is about
//! on the left, its paths in the next column, and beside them the steps of
//! the selected path, from top to bottom, with what leads from one to the
//! next on the lines between them. A branch is one level in.

use super::super::mark::{BoxMark, FlowMark};
use super::super::paths::{FlowPath, FlowPaths, FlowStep, JointMark};
use super::super::session::FlowSession;
use super::super::types::{FlowNodeKind, FlowStyle};
use super::nav::MapDirection;
use super::place::{
    BOX_FRAME_CELLS, CARD_ROW_GAP, Density, TITLE_ROW_GAP, cut_note, cut_title, grow,
};
use super::wrap::width;
use super::{
    GROUP_ID_PREFIX, GroupTone, MapBox, MapBoxKind, MapJoint, MapLayout, MapLink, MapMark,
    MapSizes, MapView, MapZoom,
};
use crate::flow::{FlowLayout, FlowSpan};

/// Empty columns between two columns of boxes.
const COLUMN_GAP: usize = 4;
/// Columns from the left of a step's box to the line under it.
const JOINT_INSET: usize = 3;
/// How far a branch is moved to the right.
const SIDE_INDENT: usize = JOINT_INSET + 2;
/// The narrowest that the first box wraps its text, in cells.
const ROOT_CELLS: usize = 26;
/// The widest a title gets in a minimap, in cells: it has one column.
const MINI_TITLE_CELLS: usize = 20;
/// Between the mark of a line and its text.
const JOINT_TEXT: usize = 2;

/// What is selected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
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
    const fn path(self) -> usize {
        match self {
            Self::Whole => 0,
            Self::Path(path) | Self::Step(path, _) => path,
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
        (Place::Whole, MapDirection::Right) => path_at(0),
        (Place::Whole, _) => None,
        (Place::Path(_), MapDirection::Left) => first(),
        (Place::Path(at), MapDirection::Up) => at.checked_sub(1).and_then(path_at),
        (Place::Path(at), MapDirection::Down) => path_at(at + 1),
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
    let (Some(paths), Some(first)) = (&session.paths, session.nodes.first()) else {
        return MapLayout::default();
    };
    let place = Place::of(session, paths, view);
    let says_more = view.zoom == MapZoom::Part;
    let shows_steps = view.zoom != MapZoom::Groups;
    let drawing = Drawing {
        session,
        selected: view.selected.as_deref().unwrap_or(&session.active_node),
        says_more,
        sizes,
    };
    let steps = |(at, path): (usize, &FlowPath)| drawing.steps((at, path), place);
    let columns = paths.paths.iter().enumerate().filter(|_| shows_steps);
    let open = columns.clone().nth(place.path());
    if density == Density::Mini {
        let mut column = open.map(steps).unwrap_or_default();
        for b in &mut column.boxes {
            cut_title(b, MINI_TITLE_CELLS);
        }
        return column.into_map(sizes);
    }
    let mut boxes = drawing.paths(paths, place);
    let widest = |boxes: &[MapBox]| boxes.iter().map(|b| b.x + b.width).max().unwrap_or(0);
    let paths_width = widest(&boxes);
    // Of all the paths, so that going from one to another moves nothing.
    let steps_width = columns.map(|path| widest(&steps(path).boxes)).max();
    let others = paths_width + COLUMN_GAP + steps_width.map_or(0, |width| width + COLUMN_GAP);
    let line = first.card.as_ref().and_then(|card| card.lines.first());
    let mut root = drawing.new_box(
        (first.id.clone(), &first.title),
        line.map_or(&[], Vec::as_slice),
        MapBoxKind::Node(first.kind),
    );
    if says_more {
        let most = sizes.textwidth.saturating_sub(BOX_FRAME_CELLS).max(1);
        let left = sizes.view.0.saturating_sub(others + BOX_FRAME_CELLS);
        grow(&mut root, &first.body, left.max(ROOT_CELLS).min(most));
    }
    root.selected = place == Place::Whole;
    let left = root.width + COLUMN_GAP;
    for b in &mut boxes {
        b.x += left;
    }
    boxes.insert(0, root);
    let mut links: Vec<MapLink> = (1..boxes.len()).map(|to| link(&boxes, 0, to)).collect();
    let mut joints = Vec::new();
    if let Some(mut column) = open.map(steps).filter(|column| !column.boxes.is_empty()) {
        let from = 1 + place.path();
        let height = boxes.iter().map(|b| b.y + b.height).max().unwrap_or(0);
        let top = boxes[from].y.min(height.saturating_sub(column.height));
        column.shift(left + paths_width + COLUMN_GAP, top);
        let to = boxes.len() + column.first;
        boxes.extend(column.boxes);
        joints = column.joints;
        links.push(link(&boxes, from, to));
    }
    MapLayout {
        joints,
        width: widest(&boxes),
        height: boxes.iter().map(|b| b.y + b.height).max().unwrap_or(0),
        boxes,
        links,
        shape: FlowLayout::Tree,
        line_detour: sizes.line_detour,
        ..MapLayout::default()
    }
    .with_room_for_joints()
}

fn link(boxes: &[MapBox], from: usize, to: usize) -> MapLink {
    MapLink {
        from,
        to,
        tree: true,
        label: None,
        style: FlowStyle::Default,
        dimmed: boxes[to].dimmed,
    }
}

impl MapLayout {
    /// Makes the map as large as its lines need.
    fn with_room_for_joints(mut self) -> Self {
        for joint in &self.joints {
            let end = joint.x + JOINT_TEXT + width(&joint.text);
            self.width = self.width.max(end);
            self.height = self.height.max(joint.y + 1);
        }
        self
    }
}

/// The steps of one path, placed from the first row and column.
#[derive(Debug, Default)]
struct Column {
    boxes: Vec<MapBox>,
    joints: Vec<MapJoint>,
    height: usize,
    /// The box that the path starts with.
    first: usize,
}

impl Column {
    fn shift(&mut self, x: usize, y: usize) {
        for b in &mut self.boxes {
            (b.x, b.y) = (b.x + x, b.y + y);
        }
        for joint in &mut self.joints {
            (joint.x, joint.y) = (joint.x + x, joint.y + y);
        }
    }

    fn into_map(self, sizes: MapSizes) -> MapLayout {
        // Its lines have no text: there is no room for it.
        let joints = self.joints.into_iter().map(|joint| MapJoint {
            text: String::new(),
            ..joint
        });
        MapLayout {
            joints: joints.collect(),
            width: self.boxes.iter().map(|b| b.x + b.width).max().unwrap_or(0),
            height: self.height,
            boxes: self.boxes,
            shape: FlowLayout::Tree,
            line_detour: sizes.line_detour,
            ..MapLayout::default()
        }
    }
}

/// What the boxes of a map have in common.
#[derive(Clone, Copy)]
struct Drawing<'a> {
    session: &'a FlowSession,
    /// The id of the selected box or node.
    selected: &'a str,
    /// Whether a box has more than its title.
    says_more: bool,
    sizes: MapSizes,
}

impl Drawing<'_> {
    fn new_box(self, (id, title): (String, &str), note: &[FlowSpan], kind: MapBoxKind) -> MapBox {
        let note = if self.says_more { note } else { &[] };
        let cells: usize = note.iter().map(|span| width(&span.text)).sum();
        MapBox {
            id,
            title: title.to_owned(),
            note: note.to_vec(),
            body: Vec::new(),
            kind,
            x: 0,
            y: 0,
            width: width(title).max(cells) + BOX_FRAME_CELLS,
            height: 1 + usize::from(!note.is_empty()),
            selected: false,
            dimmed: false,
            mark: None,
            style: FlowStyle::default(),
            is_label: false,
            card: None,
        }
    }

    /// Puts Ruvi's mark on `b`, the box of `step`. Its line gives the mark
    /// its room, so that an answer moves no box.
    fn mark(self, b: &mut MapBox, step: &FlowStep) {
        let Some(mark) = self.mark_of(step) else {
            return;
        };
        if !self.says_more {
            let mark = BoxMark::after_title(mark);
            b.width += mark.cells();
            b.mark = Some(mark);
            return;
        }
        let mark = BoxMark::on_note(mark, b.note.is_empty());
        let room = b.width.saturating_sub(BOX_FRAME_CELLS + mark.cells());
        let count = b.note.first().map_or(0, |span| width(&span.text));
        b.note = cut_note(std::mem::take(&mut b.note), room.max(count));
        let cells: usize = b.note.iter().map(|span| width(&span.text)).sum();
        b.width = b.width.max(cells + mark.cells() + BOX_FRAME_CELLS);
        b.mark = Some(mark);
        b.height = 1 + usize::from(b.has_note());
    }

    /// What can run or needs a change in any part of `step`, or that all of
    /// them have the same answer.
    fn mark_of(self, step: &FlowStep) -> Option<FlowMark> {
        let marks = step.nodes.iter().map(|id| self.session.marks.get(id));
        let marks: Vec<Option<FlowMark>> = marks.map(Option::<&_>::copied).collect();
        let any = |wanted| marks.contains(&Some(wanted)).then_some(wanted);
        let first = marks.first().copied().flatten();
        any(FlowMark::CanRun)
            .or_else(|| any(FlowMark::NeedsChange))
            .or_else(|| first.filter(|_| marks.iter().all(|mark| *mark == first)))
    }

    /// Whether the active filter leaves out all the nodes of `step`.
    fn is_dimmed(self, step: &FlowStep) -> bool {
        let Some(tag) = self.session.active_filter.as_deref() else {
            return false;
        };
        let mut nodes = self.session.nodes.iter();
        !nodes.any(|n| step.nodes.contains(&n.id) && n.tags.iter().any(|t| t == tag))
    }

    /// The column of the paths, from the first row and column.
    fn paths(self, paths: &FlowPaths, place: Place) -> Vec<MapBox> {
        let gap = if self.says_more {
            CARD_ROW_GAP
        } else {
            TITLE_ROW_GAP
        };
        let mut y = 0;
        let boxes = paths.paths.iter().enumerate().map(|(at, path)| {
            let is_risk = path.steps.iter().any(|s| s.kind == FlowNodeKind::Risk);
            let tone = if is_risk {
                GroupTone::Risk
            } else {
                GroupTone::Plain
            };
            let kind = MapBoxKind::Group { hidden: 0, tone };
            let mut b = self.new_box((path_id(path), &path.label), &path.note, kind);
            b.y = y;
            b.selected = place == Place::Path(at);
            b.dimmed = path.steps.iter().all(|step| self.is_dimmed(step));
            y += b.height + gap;
            b
        });
        boxes.collect()
    }

    /// The column of the steps of `path`.
    fn steps(self, (path_at, path): (usize, &FlowPath), place: Place) -> Column {
        let mut column = Column::default();
        for (at, step) in path.steps.iter().enumerate() {
            let goes_on = path.steps[at..].iter().any(|step| !step.is_side);
            for joint in &step.before {
                let mark = match joint.mark {
                    JointMark::Fork if !goes_on => MapMark::LastFork,
                    mark => MapMark::Path(mark),
                };
                column.joint(mark, &joint.text);
            }
            if at == 0 {
                column.first = column.boxes.len();
            }
            let kind = MapBoxKind::Node(step.kind);
            let is_selected = place == Place::Step(path_at, at);
            let own = step.nodes.first().map_or("", String::as_str);
            let id = if is_selected { self.selected } else { own };
            let mut b = self.new_box((id.to_owned(), &step.title), &step.note, kind);
            b.selected = is_selected;
            b.dimmed = self.is_dimmed(step);
            self.mark(&mut b, step);
            if b.selected && self.says_more {
                let cells = b.width.saturating_sub(BOX_FRAME_CELLS).max(ROOT_CELLS);
                grow(&mut b, &step.text, cells.min(self.sizes.textwidth));
            }
            b.y = column.height;
            if step.is_side {
                b.x = SIDE_INDENT;
                let rows = (0..b.height).filter(|_| goes_on);
                column.joints.extend(rows.map(|row| MapJoint {
                    x: JOINT_INSET,
                    y: b.y + row,
                    mark: MapMark::Way,
                    text: String::new(),
                }));
            }
            column.height += b.height;
            column.boxes.push(b);
        }
        for (at, end) in path.end.iter().enumerate() {
            let mark = match end.mark {
                JointMark::Fork if at + 1 == path.end.len() => MapMark::LastFork,
                mark => MapMark::Path(mark),
            };
            column.joint(mark, &end.text);
        }
        column
    }
}

impl Column {
    /// Adds a line under what is there.
    fn joint(&mut self, mark: MapMark, text: &str) {
        self.joints.push(MapJoint {
            x: JOINT_INSET,
            y: self.height,
            mark,
            text: text.to_owned(),
        });
        self.height += 1;
    }
}

#[cfg(test)]
#[path = "paths_tests.rs"]
mod tests;
