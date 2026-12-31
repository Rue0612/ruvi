//! The open folders that stay on screen while the user is in one of them
//! ([`FlowSession::map_folders`], decision 0145), such as the projects that
//! are open. Only that one shows its cards; the others are closed, as tabs
//! over it or in a column beside it.

use serde::{Deserialize, Serialize};

use super::super::card::{FlowBorder, FlowLayout};
use super::super::session::FlowSession;
use super::around::card_box;
use super::folders::{FoldersPlace, MapFolders};
use super::nav::MapDirection;
use super::{MapBox, MapBoxKind, MapLayout, MapSizes, MapView, open_folder};

/// Empty columns at both ends of the tabs, and outside the column.
const EDGE: usize = 1;
/// Empty rows over the folders, for the names of those that don't fit.
const NAMES_ROWS: usize = 1;
/// Empty columns between two tabs, and between the column and the folder.
const GAP: usize = 2;
/// The narrowest a tab gets; more than fit scroll.
const MIN_TAB: usize = 16;
/// The widest a tab gets.
const MAX_TAB: usize = 26;
/// Rows of a tab: the title, and its lines in one row.
const TAB_ROWS: usize = 2;
/// Columns of the folders beside the open one.
const COLUMN: usize = 26;
/// Empty rows between two folders of the column.
const COLUMN_GAP: usize = 1;
/// Rows of a folder of the column over its lines: its tab and its title.
const COLUMN_HEAD: usize = 2;
/// The narrowest view with room for the column. A narrower one has tabs.
const COLUMN_VIEW: usize = 80;

/// Where the closed folders of a map stand (`map_folders_layout`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MapFoldersLayout {
    /// Over the open one, in a row that never changes its order.
    #[default]
    Tabs,
    /// In a column beside it; over it in a narrow view.
    Side,
}

/// The name of the map that node `at` is on.
fn map_of(session: &FlowSession, at: usize) -> Option<&str> {
    session.nodes[at].card.as_ref()?.map.as_deref()
}

/// The folders that stay on screen, in order. Fewer than two are none.
fn all(session: &FlowSession) -> Vec<usize> {
    if session.layout != FlowLayout::Around {
        return Vec::new();
    }
    let ids = session.map_folders.iter();
    let nodes = ids.filter_map(|id| session.node_index(id));
    let folders = nodes.filter(|at| open_folder::of(session, map_of(session, *at)) == Some(*at));
    let folders: Vec<_> = folders.collect();
    if folders.len() < 2 {
        Vec::new()
    } else {
        folders
    }
}

/// The names of their maps.
pub(super) fn maps(session: &FlowSession) -> Vec<Option<&str>> {
    let folders = all(session).into_iter();
    folders.map(|at| map_of(session, at)).collect()
}

/// Whether `folder` is one of them.
pub(super) fn holds(session: &FlowSession, folder: usize) -> bool {
    all(session).contains(&folder)
}

/// The id of the folder among them that map `level` is.
pub(super) fn root(session: &FlowSession, level: Option<&str>) -> Option<String> {
    let mut folders = all(session).into_iter();
    let folder = folders.find(|at| map_of(session, *at) == level)?;
    Some(session.nodes[folder].id.clone())
}

/// The part of the view that the open folder has left, and what is around it.
pub(super) struct Beside {
    pub(super) folders: MapFolders,
    /// The first column of the open folder.
    pub(super) left: usize,
    /// Columns the others take from it.
    pub(super) cols: usize,
    /// Rows the others take from it.
    pub(super) rows: usize,
}

/// Puts the other folders around `folder`; `None` when it has none.
pub(super) fn lay_out(
    session: &FlowSession,
    folder: usize,
    layout: MapFoldersLayout,
    sizes: MapSizes,
) -> Option<Beside> {
    let folders = all(session);
    let open = folders.iter().position(|at| *at == folder)?;
    let beside = layout == MapFoldersLayout::Side && sizes.view.0 >= COLUMN_VIEW;
    Some(if beside {
        column(session, &folders, open, sizes)
    } else {
        tabs(session, &folders, open, sizes)
    })
}

/// The first of `count` in a row of `all` that has the one at `near` in it.
fn first_shown(near: usize, count: usize, all: usize) -> usize {
    near.saturating_sub(count / 2).min(all - count)
}

fn titles(session: &FlowSession, folders: &[usize]) -> Vec<String> {
    let titles = folders.iter().map(|at| session.nodes[*at].title.clone());
    titles.collect()
}

/// The box of `folder` when it is closed.
fn closed(
    session: &FlowSession,
    folder: usize,
    at: (usize, usize),
    (width, height): (usize, usize),
) -> MapBox {
    let mut b = card_box(session, folder, at, width);
    if let Some(card) = &mut b.card {
        card.border = FlowBorder::Folder;
    }
    MapBox { height, ..b }
}

fn tabs(session: &FlowSession, folders: &[usize], open: usize, sizes: MapSizes) -> Beside {
    let room = sizes.view.0.saturating_sub(2 * EDGE) + GAP;
    let count = (room / (MIN_TAB + GAP)).clamp(1, folders.len());
    let width = (room / count).saturating_sub(GAP).clamp(1, MAX_TAB);
    let first = first_shown(open, count, folders.len());
    let shown = folders[first..first + count].iter().enumerate();
    let boxes = shown.map(|(at, folder)| {
        let place = (EDGE + at * (width + GAP), NAMES_ROWS);
        let kind = if first + at == open {
            MapBoxKind::OpenTab
        } else {
            MapBoxKind::Tab
        };
        let b = closed(session, *folder, place, (width, TAB_ROWS));
        MapBox { kind, ..b }
    });
    Beside {
        folders: MapFolders {
            place: FoldersPlace::Tabs,
            boxes: boxes.collect(),
            open: open - first,
            before: titles(session, &folders[..first]),
            after: titles(session, &folders[first + count..]),
            ..MapFolders::default()
        },
        left: 0,
        cols: 0,
        // One of them stands for the first row of the open folder.
        rows: TAB_ROWS - 1,
    }
}

fn column(session: &FlowSession, folders: &[usize], open: usize, sizes: MapSizes) -> Beside {
    // At the side the user came from: the first folder is at the left.
    let (x, left) = if open == 0 {
        (sizes.view.0 - EDGE - COLUMN, 0)
    } else {
        (EDGE, COLUMN + GAP)
    };
    let others = folders.iter().filter(|at| **at != folders[open]);
    let others: Vec<usize> = others.copied().collect();
    let lines = |at: &usize| {
        session.nodes[*at]
            .card
            .as_ref()
            .map_or(0, |c| c.lines.len())
    };
    let lines = others.iter().map(lines).max().unwrap_or(0);
    let height = COLUMN_HEAD + lines;
    let room = sizes.view.1.saturating_sub(NAMES_ROWS) + COLUMN_GAP;
    let count = (room / (height + COLUMN_GAP)).clamp(1, others.len());
    let first = first_shown(open, count, others.len());
    let shown = others[first..first + count].iter().enumerate();
    let boxes = shown.map(|(at, folder)| {
        let place = (x, NAMES_ROWS + at * (height + COLUMN_GAP));
        let b = closed(session, *folder, place, (COLUMN, height));
        MapBox {
            kind: MapBoxKind::Beside,
            ..b
        }
    });
    let boxes: Vec<_> = boxes.collect();
    Beside {
        folders: MapFolders {
            place: FoldersPlace::Side,
            open: boxes.len(),
            boxes,
            before: titles(session, &others[..first]),
            after: titles(session, &others[first + count..]),
            ..MapFolders::default()
        },
        left,
        cols: COLUMN + GAP,
        rows: 0,
    }
}

/// Where to go from the selected open folder toward `direction`: to the one
/// before it or after it, wherever they stand, or down to its first card.
pub(super) fn toward(
    session: &FlowSession,
    map: &MapLayout,
    direction: MapDirection,
) -> Option<String> {
    if !map.is_on_folder() {
        return None;
    }
    let folders = all(session);
    let open = map.open_folder()?;
    let at = folders
        .iter()
        .position(|at| session.nodes[*at].id == open.id)?;
    let next = match direction {
        MapDirection::Left => at.checked_sub(1)?,
        MapDirection::Right => at + 1,
        MapDirection::Down => {
            let first = map.boxes.iter().find(|b| !b.is_label);
            return first.map(|b| b.id.clone());
        }
        MapDirection::Up => return None,
    };
    Some(session.nodes[*folders.get(next)?].id.clone())
}

impl MapLayout {
    /// Whether the user is on the open folder itself, with others around it.
    pub(super) fn is_on_folder(&self) -> bool {
        !self.folders.boxes.is_empty() && self.open_folder().is_some_and(|b| b.selected)
    }
}

impl MapView {
    /// Shows the map of node `id` when it is one of the folders that stay on
    /// screen.
    pub(super) fn show_folder(&mut self, session: &FlowSession, id: &str) {
        let folder = session.node_index(id);
        let Some(folder) = folder.filter(|at| holds(session, *at)) else {
            return;
        };
        let map = map_of(session, folder).map(str::to_owned);
        if self.level != map {
            self.level = map;
            self.came.clear();
            self.reframe();
        }
    }
}

#[cfg(test)]
#[path = "folder_row_tests.rs"]
mod tests;
