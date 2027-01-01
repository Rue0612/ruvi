//! Going to the card a plugin asks for ([`FlowSession::asked`]) on a map of
//! cards, also when it is on another of the flow's maps.

use std::collections::{BTreeSet, VecDeque};

use super::super::card::FlowLayout;
use super::super::session::FlowSession;
use super::{MapSizes, MapStep, MapView, MapZoom, around, board, folder_row, placed};

/// The cards to open, one after the other, to get from the outer map, or from
/// that of a folder that stays on screen, to map `name`. Empty when no cards
/// lead there.
pub(super) fn way_to(session: &FlowSession, name: &str) -> Vec<MapStep> {
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    let folders = folder_row::maps(session).into_iter();
    let starts = std::iter::once(None).chain(folders.flatten().map(Some));
    let mut next: VecDeque<(Option<&str>, Vec<MapStep>)> =
        starts.map(|map| (map, Vec::new())).collect();
    while let Some((map, way)) = next.pop_front() {
        for node in placed::nodes_on(session, map) {
            let id = &session.nodes[node].id;
            let Some(opens) = placed::opened_by(session, id) else {
                continue;
            };
            if !seen.insert(opens) {
                continue;
            }
            let mut way = way.clone();
            way.push(MapStep {
                map: map.map(str::to_owned),
                card: id.clone(),
            });
            if opens == name {
                return way;
            }
            next.push_back((Some(opens), way));
        }
    }
    Vec::new()
}

impl MapView {
    /// The view a map of `session` opens with. A map of cards starts on the
    /// flow's active node, and leaves it only for [`Self::follow`]; a tree
    /// says what each node is about.
    #[must_use]
    pub fn opening(session: &FlowSession) -> Self {
        let cards = session.layout != FlowLayout::Tree;
        Self {
            selected: cards.then(|| session.active_node.clone()),
            zoom: if cards {
                MapZoom::default()
            } else {
                MapZoom::Part
            },
            ..Self::default()
        }
    }

    /// Goes to the card the plugin asked for, if any, on the map it is on.
    /// The card comes to the middle of the view. Returns whether there was one.
    pub fn follow(
        &mut self,
        session: &mut FlowSession,
        sizes: MapSizes,
        view: (usize, usize),
    ) -> bool {
        let Some(id) = session.asked.take() else {
            return false;
        };
        let Some(node) = session.node_index(&id) else {
            return false;
        };
        if !board::can_follow(session, &id) {
            return false;
        }
        if session.layout == FlowLayout::Modules {
            self.show_part(session, node);
            let map = self.layout_cached(session, sizes);
            self.center_selected(&map, view);
            return true;
        }
        let card = session.nodes[node].card.as_ref();
        let map = card.and_then(|c| c.map.clone());
        let level = if session.layout.is_board() {
            // The whole board has every card.
            self.level.as_ref().and(map)
        } else if placed::is_placed(session) {
            map
        } else {
            let hub = around::hub_id(session, &id);
            self.level
                .clone()
                .filter(|level| Some(level) == hub.as_ref())
        };
        if level != self.level {
            self.came = level
                .as_deref()
                .map_or_else(Vec::new, |name| way_to(session, name));
            self.level = level;
            self.reframe();
        }
        let _ = self.select(session, &id);
        let map = self.layout_cached(session, sizes);
        self.center_selected(&map, view);
        true
    }
}

#[cfg(test)]
#[path = "follow_tests.rs"]
mod tests;
