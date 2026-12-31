//! The ways to see one flow of cards: its map, its board and its timeline.
//! They are the same cards, so the selected one, and the map the user went
//! into, stay the same from one to the next. A card that is not on the new
//! view gives way to the one that holds it, or to one it holds.

use super::super::card::FlowLayout;
use super::super::session::FlowSession;
use super::{MapSizes, MapView, MapZoom, board, folders, modules, open_folder, placed};

impl FlowSession {
    /// The ways the user can see this flow, in the order they go through
    /// them. Empty when there is only one.
    #[must_use]
    pub fn views(&self) -> Vec<FlowLayout> {
        if self.layout == FlowLayout::Tree {
            return Vec::new();
        }
        if self.layout.is_code() {
            if modules::has_places(self) {
                return vec![FlowLayout::Modules, FlowLayout::Grid];
            }
            return Vec::new();
        }
        let has = |layout: &FlowLayout| match layout {
            FlowLayout::Tree | FlowLayout::Modules | FlowLayout::Grid => false,
            FlowLayout::Around => placed::is_placed(self) || !self.edges.is_empty(),
            FlowLayout::Columns => !self.columns.is_empty(),
            FlowLayout::Stages => !self.stages.is_empty(),
        };
        let all = [FlowLayout::Around, FlowLayout::Columns, FlowLayout::Stages];
        let views: Vec<_> = all.into_iter().filter(has).collect();
        if views.len() < 2 { Vec::new() } else { views }
    }

    /// What the user calls the flow seen as `layout`.
    #[must_use]
    pub fn view_name(&self, layout: FlowLayout) -> &str {
        match layout {
            FlowLayout::Columns => "Board",
            FlowLayout::Stages => "Timeline",
            FlowLayout::Modules => "By module",
            FlowLayout::Grid => "From above",
            _ if self.map_name.is_empty() => "Map",
            _ => &self.map_name,
        }
    }

    /// The view after the one on screen, or before it.
    #[must_use]
    pub fn next_view(&self, forward: bool) -> Option<FlowLayout> {
        let views = self.views();
        let at = views.iter().position(|view| *view == self.layout);
        let step = if forward { 1 } else { views.len().max(1) - 1 };
        let next = at.map_or(0, |at| (at + step) % views.len());
        views.get(next).copied()
    }

    /// How many cards wait for the user, on any of the flow's maps.
    #[must_use]
    pub fn waiting(&self) -> usize {
        self.nodes.iter().filter(|n| waits(n)).count()
    }

    /// The nodes on map `level` as the flow is seen now, in reading order.
    fn shown_on(&self, level: Option<&str>) -> Vec<usize> {
        if self.layout.is_board() {
            board::in_order(self, level)
        } else {
            let nodes = open_folder::in_order(self, level);
            nodes.unwrap_or_else(|| placed::nodes_on(self, level))
        }
    }

    /// The card that opens the map node `at` is on.
    #[must_use]
    pub fn holder_of(&self, at: usize) -> Option<usize> {
        let map = self.nodes.get(at)?.card.as_ref()?.map.as_deref()?;
        let opens = |at: &usize| {
            let card = self.nodes[*at].card.as_ref();
            card.and_then(|c| c.opens.as_deref()) == Some(map) && !placed::opens_its_own(self, *at)
        };
        (0..self.nodes.len()).find(opens)
    }

    /// The heading node `at` stands under in an open folder.
    fn heading_of(&self, at: usize) -> Option<usize> {
        let under = self.nodes[at].card.as_ref()?.under.as_deref()?;
        self.node_index(under)
    }

    /// Node `at`, the card that holds it, the one that holds that, and so on.
    pub fn holders(&self, at: usize) -> impl Iterator<Item = usize> {
        // Two maps may open each other.
        let most = self.nodes.len();
        std::iter::successors(Some(at), |at| self.holder_of(*at)).take(most)
    }

    /// Which of the cards `shown` stands for node `from`: itself, the one the
    /// user was on before when `from` holds it, the first `from` holds, or the
    /// one that holds `from`.
    fn stand_in(&self, shown: &[usize], from: &str, before: Option<&str>) -> Option<usize> {
        let is_shown = |at: &usize| shown.contains(at);
        let before = before.and_then(|id| self.node_index(id)).filter(is_shown);
        let other = before.or_else(|| shown.first().copied());
        let Some(from) = self.node_index(from) else {
            return other;
        };
        if is_shown(&from) {
            return Some(from);
        }
        if let Some(folder) = folders::of_card(self, from) {
            return Some(folder);
        }
        let in_folder = |at: usize| {
            let card = self.nodes[at].card.as_ref();
            card.is_some_and(|card| card.folder.as_ref() == Some(&self.nodes[from].id))
        };
        let held = |at: &usize| in_folder(*at) || self.holders(*at).any(|holder| holder == from);
        before
            .filter(held)
            .or_else(|| shown.iter().copied().find(held))
            .or_else(|| self.heading_of(from).filter(is_shown))
            .or_else(|| self.holders(from).find(is_shown))
            .or(other)
    }
}

fn waits(node: &super::super::types::FlowNodeState) -> bool {
    node.card.as_ref().is_some_and(|card| card.waits)
}

impl MapView {
    /// Shows `session` as `layout`, on the same card or the one that stands
    /// for it. Returns whether that changed anything.
    pub fn show_as(
        &mut self,
        session: &mut FlowSession,
        layout: FlowLayout,
        sizes: MapSizes,
        view: (usize, usize),
    ) -> bool {
        if session.layout == layout || !session.views().contains(&layout) {
            return false;
        }
        if layout.is_code() {
            self.show_parts_as(session, layout);
            let map = self.layout_cached(session, sizes);
            self.center_selected(&map, view);
            return true;
        }
        let from = self.selected.clone();
        let from = from.unwrap_or_else(|| session.active_node.clone());
        session.layout = layout;
        session.bump_revision();
        self.zoom = MapZoom::default();
        if !placed::is_placed(session) {
            self.level = None;
        }
        // A map with no card on this view shows the one it was opened from.
        let mut shown = session.shown_on(self.level.as_deref());
        while shown.is_empty() && self.level.is_some() {
            self.level = self.came.pop().and_then(|step| step.map);
            shown = session.shown_on(self.level.as_deref());
        }
        self.reframe();
        let card = session.stand_in(&shown, &from, self.kept.as_deref());
        if let Some(id) = card.map(|at| session.nodes[at].id.clone()) {
            let _ = self.select(session, &id);
            let map = self.layout_cached(session, sizes);
            self.center_selected(&map, view);
        }
        true
    }

    /// Goes to the next card that waits for the user, on whatever map it is.
    /// One that is only on the map is shown there. Returns whether there is
    /// one.
    pub fn next_waiting(
        &mut self,
        session: &mut FlowSession,
        sizes: MapSizes,
        view: (usize, usize),
    ) -> bool {
        let from = self.selected.as_deref();
        let from = session.node_index(from.unwrap_or(&session.active_node));
        let after = from.map_or(0, |at| at + 1);
        let all = 0..session.nodes.len();
        let mut order = all.clone().skip(after).chain(all.take(after));
        let Some(next) = order.find(|at| waits(&session.nodes[*at])) else {
            return false;
        };
        let id = session.nodes[next].id.clone();
        if !board::can_follow(session, &id) {
            session.layout = FlowLayout::Around;
            session.bump_revision();
        }
        session.asked = Some(id);
        self.follow(session, sizes, view)
    }
}

#[cfg(test)]
#[path = "views_tests.rs"]
mod tests;
