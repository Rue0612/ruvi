//! The folders over a timeline, such as the versions of a project
//! ([`FlowSession::folders`]). They stand in one row that stays on screen, and
//! the timeline shows the cards of one of them: the one the user is on, or
//! the one of the card they are on.

use std::collections::BTreeMap;

use super::super::card::{FlowBorder, FlowLayout};
use super::super::session::FlowSession;
use super::around::card_box;
use super::nav::MapDirection;
use super::{MapBox, MapLayout, MapSizes, MapView, board};

/// Empty columns at both ends of the row.
const EDGE: usize = 1;
/// Empty columns between two folders, where a line may join them.
const GAP: usize = 2;
/// The narrowest a folder gets; more than fit scroll.
const MIN_WIDTH: usize = 12;
/// The widest a folder gets.
const MAX_WIDTH: usize = 20;
/// The row over the folders, with the names of those that don't fit.
const NAMES_ROWS: usize = 1;
/// The line under the folders, which says which one is open.
const LINE_ROWS: usize = 1;
/// Rows of the view that show the folders whole. A shorter one shows their
/// tab and title.
const TALL_VIEW: usize = 18;
/// Rows of a folder without its lines: its tab and its title.
const SHORT_FOLDER: usize = 2;

/// Where the folders that stay on screen stand.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FoldersPlace {
    /// Over a timeline, joined by lines.
    #[default]
    Timeline,
    /// Over an open folder, whose tabs they are.
    Tabs,
    /// Beside an open folder, which is not among them.
    Side,
}

/// The folders that stay on screen, in cells of the view. Empty when the flow
/// has none.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MapFolders {
    /// Where they stand.
    pub place: FoldersPlace,
    /// The folders on screen, in order.
    pub boxes: Vec<MapBox>,
    /// Whether a line joins each of them to the next one.
    pub joined: Vec<bool>,
    /// Which of them is open. None of those beside an open folder is.
    pub open: usize,
    /// The names of the folders before the first one on screen.
    pub before: Vec<String>,
    /// The names of the folders after the last one on screen.
    pub after: Vec<String>,
}

impl MapFolders {
    /// Rows from the top of the view that the folders take, with what is
    /// around them.
    #[must_use]
    pub fn rows(&self) -> usize {
        if self.place == FoldersPlace::Side {
            return 0;
        }
        let tall = self.boxes.first().map(|b| b.height);
        tall.map_or(0, |tall| NAMES_ROWS + tall + LINE_ROWS)
    }

    /// The open folder.
    #[must_use]
    pub fn open(&self) -> Option<&MapBox> {
        self.boxes.get(self.open)
    }

    /// The id of the folder at cell `(col, row)` of the view.
    #[must_use]
    pub fn hit_test(&self, col: usize, row: usize) -> Option<&str> {
        let folder = self.boxes.iter().find(|b| b.holds(col, row));
        folder.map(|b| b.id.as_str())
    }
}

/// The folders of `session` that are there, in order. Only its timeline has
/// them.
fn all(session: &FlowSession) -> Vec<usize> {
    if session.layout != FlowLayout::Stages {
        return Vec::new();
    }
    let ids = session.folders.iter();
    ids.filter_map(|id| session.node_index(id)).collect()
}

/// The place among `folders` of the one that holds `node`. A card with a
/// stage that names none is in the first one, so no card gets lost.
fn holder(session: &FlowSession, folders: &[usize], node: usize) -> Option<usize> {
    if folders.contains(&node) {
        return None;
    }
    let card = session.nodes[node].card.as_ref()?;
    let named = card.folder.as_deref();
    let named = named.and_then(|id| folders.iter().position(|f| session.nodes[*f].id == id));
    named.or_else(|| (card.stage.is_some() && !folders.is_empty()).then_some(0))
}

/// The folder that stands for node `at` when the timeline doesn't show it.
pub(super) fn of_card(session: &FlowSession, at: usize) -> Option<usize> {
    let folders = all(session);
    holder(session, &folders, at).map(|folder| folders[folder])
}

/// Whether node `at` shows only on the timeline: it is a folder, or it is in
/// one and has no place on a map.
pub(super) fn only_on_timeline(session: &FlowSession, at: usize) -> bool {
    let node = &session.nodes[at];
    let in_folder = node
        .card
        .as_ref()
        .is_some_and(|card| card.folder.is_some() && card.map.is_none() && card.place.is_none());
    if session.layout.is_code() {
        return false;
    }
    in_folder || session.folders.contains(&node.id)
}

/// The nodes in each of `folders` that show when it is open: those with a
/// stage, or all of them where none has one.
fn shown_in(session: &FlowSession, folders: &[usize]) -> Vec<Shown> {
    let mut held = vec![Shown::default(); folders.len()];
    for node in 0..session.nodes.len() {
        let Some(folder) = holder(session, folders, node) else {
            continue;
        };
        let staged = board::heading(session.layout, &session.nodes[node]).is_some();
        let held = &mut held[folder];
        if staged && !held.staged {
            *held = Shown {
                nodes: Vec::new(),
                staged,
            };
        }
        if staged == held.staged {
            held.nodes.push(node);
        }
    }
    held
}

/// What a folder shows when it is open.
#[derive(Clone, Debug, Default)]
struct Shown {
    nodes: Vec<usize>,
    /// Whether they have a stage: the others show as a list.
    staged: bool,
}

/// The nodes the folders of `session` show, those of the first stage first and
/// those without one last; `None` when it has no folders.
pub(super) fn in_order(session: &FlowSession) -> Option<Vec<usize>> {
    let folders = all(session);
    if folders.is_empty() {
        return None;
    }
    let shown = shown_in(session, &folders);
    let mut nodes: Vec<_> = shown.into_iter().flat_map(|shown| shown.nodes).collect();
    nodes.sort_by_key(|node| {
        let stage = board::heading(session.layout, &session.nodes[*node]);
        let mut stages = session.stages.iter();
        let at = stage.map(|label| stages.position(|stage| stage.label == label));
        // One the flow doesn't list comes after those it does.
        at.map_or(usize::MAX, |at| at.unwrap_or(session.stages.len()))
    });
    Some(nodes)
}

/// Whether the timeline can show node `at`; `None` when it has no folders.
pub(super) fn can_show(session: &FlowSession, at: usize) -> Option<bool> {
    let nodes = in_order(session)?;
    Some(nodes.contains(&at) || all(session).contains(&at))
}

/// The open folder and what it shows.
pub(super) struct Open {
    pub(super) row: MapFolders,
    pub(super) nodes: Vec<usize>,
    /// Whether its cards show as a list.
    pub(super) list: bool,
}

/// The folders of the timeline `view` is on, if it has any.
pub(super) fn open(session: &FlowSession, view: &MapView, sizes: MapSizes) -> Option<Open> {
    let folders = all(session);
    let mut shown = shown_in(session, &folders);
    let on = |id: &str| {
        let node = session.node_index(id)?;
        let itself = folders.iter().position(|f| *f == node);
        itself.or_else(|| holder(session, &folders, node))
    };
    let wanted = [view.selected.as_deref(), Some(session.active_node.as_str())];
    let open = wanted.into_iter().flatten().find_map(on);
    let first = || first_to_do(session, &shown);
    let open = open.unwrap_or_else(first);
    if folders.is_empty() {
        return None;
    }
    let Shown { nodes, staged } = shown.swap_remove(open);
    Some(Open {
        row: lay_out(session, &folders, open, sizes),
        nodes,
        list: !staged,
    })
}

/// The first folder with a card in the first stage, else with one in any.
fn first_to_do(session: &FlowSession, shown: &[Shown]) -> usize {
    let first = session.stages.first().map(|stage| stage.label.as_str());
    let now = |node: &usize| board::heading(session.layout, &session.nodes[*node]) == first;
    let has_now = |shown: &Shown| shown.staged && shown.nodes.iter().any(now);
    let at = shown.iter().position(has_now);
    at.or_else(|| shown.iter().position(|shown| shown.staged))
        .unwrap_or(0)
}

/// The row of `folders`, as many as fit, with folder `open` among them.
fn lay_out(session: &FlowSession, folders: &[usize], open: usize, sizes: MapSizes) -> MapFolders {
    let (cols, rows) = sizes.view;
    let room = cols.saturating_sub(2 * EDGE) + GAP;
    let count = (room / (MIN_WIDTH + GAP)).clamp(1, folders.len());
    let width = (room / count).saturating_sub(GAP);
    let width = width.clamp(MIN_WIDTH, MAX_WIDTH);
    let start = open.saturating_sub(count / 2).min(folders.len() - count);
    let lines = |at: &usize| {
        session.nodes[*at]
            .card
            .as_ref()
            .map_or(0, |c| c.lines.len())
    };
    let lines = if rows < TALL_VIEW {
        0
    } else {
        folders.iter().map(lines).max().unwrap_or(0)
    };
    let shown = &folders[start..start + count];
    let boxes = shown.iter().enumerate().map(|(at, folder)| {
        let x = EDGE + at * (width + GAP);
        let mut folder = card_box(session, *folder, (x, NAMES_ROWS), width);
        folder.height = SHORT_FOLDER + lines;
        if let Some(card) = &mut folder.card {
            card.border = FlowBorder::Folder;
            card.lines.truncate(lines);
        }
        folder
    });
    let joined = shown.windows(2).map(|pair| {
        let ends = [pair[0], pair[1]].map(|at| session.nodes[at].id.as_str());
        let joins = |from: &str, to: &str| ends == [from, to] || ends == [to, from];
        let mut edges = session.edges.iter();
        edges.any(|edge| joins(&edge.from, &edge.to))
    });
    let names = |folders: &[usize]| {
        let label = |at: &usize| {
            let node = &session.nodes[*at];
            let label = node.card.as_ref().map(|card| card.label.clone());
            let label = label.filter(|label| !label.is_empty());
            label.unwrap_or_else(|| node.title.clone())
        };
        folders.iter().map(label).collect()
    };
    MapFolders {
        place: FoldersPlace::Timeline,
        boxes: boxes.collect(),
        joined: joined.collect(),
        open: open - start,
        before: names(&folders[..start]),
        after: names(&folders[start + count..]),
    }
}

/// `nodes` in the order of the arrows between them: those that wait for none
/// of the others, then those that wait for these, and so on.
pub(super) fn steps(session: &FlowSession, nodes: &[usize]) -> Vec<Vec<usize>> {
    let ids = nodes.iter().map(|node| session.nodes[*node].id.as_str());
    let at: BTreeMap<&str, usize> = ids.enumerate().map(|(at, id)| (id, at)).collect();
    let before = nodes.iter().enumerate().map(|(here, node)| {
        let after = session.nodes[*node].card.iter().flat_map(|c| &c.after);
        let after = after.filter_map(|id| at.get(id.as_str()).copied());
        after.filter(|other| *other != here).collect()
    });
    let before: Vec<Vec<usize>> = before.collect();
    let mut left: Vec<usize> = (0..nodes.len()).collect();
    let mut steps: Vec<Vec<usize>> = Vec::new();
    while !left.is_empty() {
        let waits = |here: &usize| before[*here].iter().any(|other| left.contains(other));
        let (mut later, mut now): (Vec<_>, Vec<_>) = left.iter().copied().partition(waits);
        if now.is_empty() {
            // They wait for each other.
            std::mem::swap(&mut later, &mut now);
        }
        // Beside the cards they wait for, so that the arrows are short.
        let row = |other: &usize| steps.last().and_then(|s| s.iter().position(|o| o == other));
        now.sort_by_key(|here| {
            let rows = before[*here].iter().filter_map(row);
            rows.min().unwrap_or(usize::MAX)
        });
        steps.push(now);
        left = later;
    }
    let nodes_of = |step: Vec<usize>| step.into_iter().map(|here| nodes[here]).collect();
    steps.into_iter().map(nodes_of).collect()
}

/// Where the keys go from `map`'s selected card or folder toward `direction`,
/// when the folders have a say: from one to the next, down to the cards of the
/// open one, and up from the top card.
pub(super) fn toward(
    session: &FlowSession,
    map: &MapLayout,
    direction: MapDirection,
) -> Option<String> {
    let open = map.folders.open()?;
    if !open.selected {
        return (direction == MapDirection::Up).then(|| open.id.clone());
    }
    let folders = all(session);
    let at = folders
        .iter()
        .position(|f| session.nodes[*f].id == open.id)?;
    let next = match direction {
        MapDirection::Left => at.checked_sub(1)?,
        MapDirection::Right => at + 1,
        MapDirection::Down => return map.boxes.first().map(|b| b.id.clone()),
        MapDirection::Up => return None,
    };
    let next = folders.get(next)?;
    Some(session.nodes[*next].id.clone())
}

impl MapView {
    /// Goes from the selected folder to its first card. Returns whether a
    /// folder was selected.
    pub(super) fn enter_folder(&mut self, session: &mut FlowSession, map: &MapLayout) -> bool {
        if !map.folders.open().is_some_and(|open| open.selected) {
            return false;
        }
        let first = map.boxes.first().map(|b| b.id.clone());
        if let Some(first) = first {
            let _ = self.select(session, &first);
        }
        true
    }

    /// Goes from a card of the timeline to the folder that holds it. Returns
    /// whether there was one.
    pub(super) fn leave_folder(&mut self, session: &mut FlowSession) -> bool {
        let selected = self.selected.as_deref();
        let selected = session.node_index(selected.unwrap_or(&session.active_node));
        let folder = selected.and_then(|at| of_card(session, at));
        let folder = folder.map(|at| session.nodes[at].id.clone());
        folder.is_some_and(|id| self.select(session, &id))
    }
}

#[cfg(test)]
#[path = "folders_tests.rs"]
mod tests;
