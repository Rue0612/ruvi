//! The steps of one path of a flow (decision 0093), from top to bottom, with
//! the lines between them. A branch is beside the line where it leaves.

use super::super::mark::{BoxMark, FlowMark, MarkPlace};
use super::super::paths::{FlowPath, FlowStep, JointMark};
use super::super::session::FlowSession;
use super::super::types::FlowNodeKind;
use super::paths::Place;
use super::place::{BOX_FRAME_CELLS, cut_title, grow};
use super::wrap::width;
use super::{GroupTone, MapBox, MapBoxKind, MapJoint, MapLayout, MapMark, MapSizes};
use crate::flow::FlowLayout;

/// Columns from the left of a step's box to the line under it.
pub(super) const JOINT_INSET: usize = 2;
/// Between the mark of a line and its text.
const JOINT_TEXT: usize = 3;
/// How far a branch is moved to the right when it has no room beside its line.
const SIDE_INDENT: usize = JOINT_INSET + JOINT_TEXT;
/// How far the text of a step is from the left of its title: its number.
const NUMBER_CELLS: usize = 3;
/// From the words of a branch to its box.
const SIDE_ARROW: &str = " ──▸ ";
/// The widest a title gets in a minimap, in cells: it has one column.
const MINI_TITLE_CELLS: usize = 20;
/// The narrowest that the text of a step wraps, in cells.
const LEAST_TEXT_CELLS: usize = 20;

/// The steps of one path, placed from the first row and column.
#[derive(Debug, Default)]
pub(super) struct Column {
    pub(super) boxes: Vec<MapBox>,
    pub(super) joints: Vec<MapJoint>,
    pub(super) height: usize,
}

impl Column {
    pub(super) fn shift(&mut self, x: usize, y: usize) {
        for b in &mut self.boxes {
            (b.x, b.y) = (b.x + x, b.y + y);
        }
        for joint in &mut self.joints {
            (joint.x, joint.y) = (joint.x + x, joint.y + y);
        }
    }

    /// The column after the text of `joint`.
    pub(super) fn end_of(joint: &MapJoint) -> usize {
        joint.x + JOINT_TEXT + width(&joint.text)
    }

    pub(super) fn into_map(self, sizes: MapSizes) -> MapLayout {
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

    /// Adds `b`, the box of a branch, in a column of `cells`: beside the line
    /// that leads to it, or under it without room there.
    fn branch(&mut self, mut b: MapBox, cells: usize, goes_on: bool) {
        let line = self.joints.last_mut().filter(|joint| {
            let leaves = [MapMark::Path(JointMark::Fork), MapMark::LastFork];
            leaves.contains(&joint.mark) && joint.y + 1 == self.height
        });
        let beside = line.and_then(|joint| {
            let x = Self::end_of(joint) + width(SIDE_ARROW);
            (x + b.width <= cells).then_some((joint, x))
        });
        let first = if let Some((joint, x)) = beside {
            joint.text.push_str(SIDE_ARROW.trim_end());
            (b.x, b.y) = (x, joint.y);
            1
        } else {
            (b.x, b.y) = (SIDE_INDENT, self.height);
            0
        };
        b.width = cells.saturating_sub(b.x).max(b.width);
        self.boxes.push(b);
        let b = self.boxes.last_mut().expect("just added");
        b.fit_mark();
        b.grow_text();
        let rows = (first..b.height).filter(|_| goes_on);
        let ways = rows.map(|row| MapJoint {
            x: JOINT_INSET,
            y: b.y + row,
            mark: MapMark::Way,
            text: String::new(),
        });
        self.joints.extend(ways);
        self.height = b.y + b.height;
    }
}

/// What the boxes of a map have in common.
#[derive(Clone, Copy)]
pub(super) struct Drawing<'a> {
    pub(super) session: &'a FlowSession,
    /// The id of the selected box or node.
    pub(super) selected: &'a str,
    /// Whether the selected step has its text.
    pub(super) says_more: bool,
    pub(super) is_mini: bool,
}

impl Drawing<'_> {
    /// What can run or needs a change in any part of `step`, or that all of
    /// them have the same answer.
    fn mark_of(self, step: &FlowStep) -> Option<FlowMark> {
        let marks = step.nodes.iter().map(|id| self.session.marks.get(id));
        let marks: Vec<Option<FlowMark>> = marks.map(Option::<&_>::copied).collect();
        let any = |wanted| marks.contains(&Some(wanted)).then_some(wanted);
        let first = marks.first().copied().flatten();
        any(FlowMark::CanRun)
            .or_else(|| any(FlowMark::Rejected))
            .or_else(|| any(FlowMark::NeedsChange))
            .or_else(|| first.filter(|_| marks.iter().all(|mark| *mark == first)))
    }

    /// Whether `step` can run and has no answer.
    pub(super) fn waits(self, step: &FlowStep) -> bool {
        self.mark_of(step) == Some(FlowMark::CanRun)
    }

    /// Whether each part of `step` has an answer.
    pub(super) fn is_answered(self, step: &FlowStep) -> bool {
        let mut marks = step.nodes.iter().map(|id| self.session.marks.get(id));
        marks.all(|mark| mark.is_some_and(|mark| mark.is_answer()))
    }

    /// Whether the active filter leaves out all the nodes of `step`.
    pub(super) fn is_dimmed(self, step: &FlowStep) -> bool {
        let Some(tag) = self.session.active_filter.as_deref() else {
            return false;
        };
        let mut nodes = self.session.nodes.iter();
        !nodes.any(|n| step.nodes.contains(&n.id) && n.tags.iter().any(|t| t == tag))
    }

    pub(super) fn kind_of(path: &FlowPath) -> MapBoxKind {
        let is_risk = path.steps.iter().any(|s| s.kind == FlowNodeKind::Risk);
        let tone = if is_risk {
            GroupTone::Risk
        } else {
            GroupTone::Plain
        };
        MapBoxKind::Group { hidden: 0, tone }
    }

    /// The least cells that the steps of `path` need.
    pub(super) fn cells_of(self, path: &FlowPath) -> usize {
        let steps = path.steps.iter().filter(|step| !step.is_side);
        steps.map(|step| self.least_cells(step)).max().unwrap_or(0)
    }

    fn least_cells(self, step: &FlowStep) -> usize {
        // That it can run always fits in words, and an answer at least as its
        // sign, so that a long title moves the map as little as it can.
        let mark = if self.waits(step) {
            BoxMark::at_end(FlowMark::CanRun).cells()
        } else if step.only_tells {
            0
        } else {
            BoxMark::sign_at_end(FlowMark::Accepted).cells()
        };
        let note: usize = step.note.iter().map(|span| width(&span.text)).sum();
        width(&step.title) + note + mark + BOX_FRAME_CELLS
    }

    fn step_box(self, step: &FlowStep, is_selected: bool) -> MapBox {
        let own = step.nodes.first().map_or("", String::as_str);
        let id = if is_selected { self.selected } else { own };
        let mark = self.mark_of(step);
        let mut b = MapBox {
            title: step.title.clone(),
            kind: MapBoxKind::Node(step.kind),
            selected: is_selected,
            dimmed: self.is_dimmed(step),
            width: width(&step.title) + BOX_FRAME_CELLS,
            ..MapBox::row(id.to_owned())
        };
        if self.is_mini {
            b.row_end = None;
            b.mark = mark.map(BoxMark::after_title);
            b.width += b.mark.as_ref().map_or(0, BoxMark::cells);
            cut_title(&mut b, MINI_TITLE_CELLS);
            return b;
        }
        b.width = self.least_cells(step);
        b.row_end = Some(step.note.clone());
        b.mark = mark.map(BoxMark::at_end);
        if is_selected && self.says_more && !step.text.is_empty() {
            b.body = vec![step.text.clone()];
        }
        b
    }

    /// The steps of `path` in a column of `cells`.
    pub(super) fn steps(
        self,
        (path_at, path): (usize, &FlowPath),
        place: Place,
        cells: usize,
    ) -> Column {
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
            let mut b = self.step_box(step, place == Place::Step(path_at, at));
            if step.is_side {
                column.branch(b, cells, goes_on);
                continue;
            }
            b.y = column.height;
            b.width = b.width.max(cells);
            b.fit_mark();
            b.grow_text();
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

impl MapBox {
    /// An empty row of a list.
    pub(super) fn row(id: String) -> Self {
        Self {
            id,
            title: String::new(),
            note: Vec::new(),
            mark: None,
            style: crate::flow::FlowStyle::default(),
            body: Vec::new(),
            kind: MapBoxKind::Node(FlowNodeKind::Explain),
            x: 0,
            y: 0,
            width: 0,
            height: 1,
            selected: false,
            dimmed: false,
            row_end: Some(Vec::new()),
            is_label: false,
            card: None,
        }
    }

    /// Leaves the sign of a mark at the end whose words have no room.
    fn fit_mark(&mut self) {
        let Some(mark) = self.mark.as_ref().filter(|m| m.place == MarkPlace::End) else {
            return;
        };
        let words = self.row_end.iter().flatten();
        let words: usize = words.map(|span| width(&span.text)).sum();
        if BOX_FRAME_CELLS + width(&self.title) + words + mark.cells() > self.width {
            self.mark = Some(BoxMark::sign_at_end(mark.mark));
        }
    }

    /// Wraps the whole text that its body has at its own width, under the
    /// title and not under the number.
    fn grow_text(&mut self) {
        let Some(text) = self.body.pop() else {
            return;
        };
        let room = self.width.saturating_sub(BOX_FRAME_CELLS + NUMBER_CELLS);
        grow(self, &text, room.max(LEAST_TEXT_CELLS));
        for line in &mut self.body {
            line.insert_str(0, &" ".repeat(NUMBER_CELLS));
            self.width = self.width.max(width(line) + BOX_FRAME_CELLS);
        }
    }
}
