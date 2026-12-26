//! Going to the card a plugin asks for ([`FlowSession::asked`]) on an
//! [`FlowLayout::Around`] map, also
//! when it is on another of the flow's maps.

use std::collections::{BTreeSet, VecDeque};

use super::super::card::FlowLayout;
use super::super::session::FlowSession;
use super::{MapSizes, MapStep, MapView, around, placed};

/// The cards to open, one after the other, to get from the outer map to map
/// `name`. Empty when no cards lead there.
fn way_to(session: &FlowSession, name: &str) -> Vec<MapStep> {
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    let mut next: VecDeque<(Option<&str>, Vec<MapStep>)> = VecDeque::from([(None, Vec::new())]);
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
    /// flow's active node, and leaves it only for [`Self::follow`].
    #[must_use]
    pub fn opening(session: &FlowSession) -> Self {
        let cards = session.layout == FlowLayout::Around;
        Self {
            selected: cards.then(|| session.active_node.clone()),
            ..Self::default()
        }
    }

    /// Goes to the card the plugin asked for, if any, on the map it is on.
    /// The view moves only when it has to. Returns whether there was one.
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
        let level = if placed::is_placed(session) {
            let card = session.nodes[node].card.as_ref();
            card.and_then(|c| c.map.clone())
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
            self.scroll = (0, 0);
            self.scrolled = None;
        }
        let _ = self.select(session, &id);
        let map = self.layout_cached(session, sizes);
        self.keep_visible(&map, view);
        true
    }
}

#[cfg(test)]
#[path = "follow_tests.rs"]
mod tests;
