//! Two-tier cache for card-map link routing.
//!
//! - **Tier 1** caches base non-beside links and `all_apart` beside routing
//!   (`cells`, `joints`, `gaps`, `own`, `left_out`, and sorted beside group
//!   metadata), keyed on map geometry, `line_detour`, card bounds/folder
//!   borders, and link endpoints/ranks/resolved colors — independent of the
//!   selected card.
//! - **Tier 2** caches the final rendered `cells` and `joints` for the active
//!   selected card index, storing them behind [`Rc`] so repeated redraws blit
//!   without cloning `BTreeMap` or `BTreeSet` structures.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use ruvi_core::flow::map::{MapBox, MapLayout, MapLink};
use ruvi_core::flow::{FlowBorder, FlowStyle};

use crate::ui::grid::Color;
use crate::ui::render::UiTheme;

use super::card_beside::{Cells, Link, sort_beside};
use super::card_joints::Joints;
use super::card_links::{Gaps, Pipes, Rank, ends, link_color};

type BesideGroups = Vec<Vec<(usize, usize, Color)>>;

#[derive(Clone, Copy, PartialEq, Eq)]
struct BoxKey {
    x: usize,
    y: usize,
    width: usize,
    height: usize,
    is_folder: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct LinkKey {
    from: usize,
    to: usize,
    rank: Rank,
    color: Color,
}

struct Tier1Key {
    width: usize,
    height: usize,
    line_detour: usize,
    boxes: Vec<BoxKey>,
    links: Vec<LinkKey>,
}

impl Tier1Key {
    fn from_map(map: &MapLayout, theme: &UiTheme) -> Self {
        Self {
            width: map.width,
            height: map.height,
            line_detour: map.line_detour,
            boxes: map.boxes.iter().map(box_key).collect(),
            links: map.links.iter().map(|link| link_key(link, theme)).collect(),
        }
    }

    /// Validates a cache hit without allocating on the heap.
    fn matches(&self, map: &MapLayout, theme: &UiTheme) -> bool {
        self.width == map.width
            && self.height == map.height
            && self.line_detour == map.line_detour
            && self.boxes.len() == map.boxes.len()
            && self.links.len() == map.links.len()
            && self
                .boxes
                .iter()
                .zip(&map.boxes)
                .all(|(key, card)| *key == box_key(card))
            && self
                .links
                .iter()
                .zip(&map.links)
                .all(|(key, link)| *key == link_key(link, theme))
    }
}

struct Tier1Entry {
    cells: Rc<Cells>,
    joints: Rc<Joints>,
    gaps: Gaps,
    own: Vec<BTreeSet<(usize, usize)>>,
    left_out: Vec<(usize, usize)>,
    beside_groups: BesideGroups,
}

struct Tier2Entry {
    selected: Option<usize>,
    cells: Rc<Cells>,
    joints: Rc<Joints>,
}

struct CacheEntry {
    key: Tier1Key,
    tier1: Tier1Entry,
    tier2: Tier2Entry,
}

/// Cache hit and routing counters exposed for unit regression tests.
#[cfg(test)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct CacheStats {
    pub(super) tier1_hits: usize,
    pub(super) tier2_hits: usize,
    pub(super) misses: usize,
    pub(super) pipes_new_calls: usize,
    pub(super) all_apart_calls: usize,
    pub(super) selected_route_calls: usize,
}

struct CacheState {
    entry: Option<CacheEntry>,
    #[cfg(test)]
    stats: CacheStats,
}

impl CacheState {
    const fn new() -> Self {
        Self {
            entry: None,
            #[cfg(test)]
            stats: CacheStats {
                tier1_hits: 0,
                tier2_hits: 0,
                misses: 0,
                pipes_new_calls: 0,
                all_apart_calls: 0,
                selected_route_calls: 0,
            },
        }
    }
}

#[cfg(test)]
const fn record_tier2_hit(state: &mut CacheState) {
    state.stats.tier2_hits += 1;
}

#[cfg(not(test))]
const fn record_tier2_hit(_state: &mut CacheState) {}

#[cfg(test)]
const fn record_tier1_hit(state: &mut CacheState, routed: usize) {
    state.stats.tier1_hits += 1;
    state.stats.selected_route_calls += routed;
}

#[cfg(not(test))]
const fn record_tier1_hit(_state: &mut CacheState, _routed: usize) {}

#[cfg(test)]
const fn record_miss(state: &mut CacheState, ran_all_apart: bool, routed: usize) {
    state.stats.misses += 1;
    state.stats.pipes_new_calls += 1;
    if ran_all_apart {
        state.stats.all_apart_calls += 1;
    }
    state.stats.selected_route_calls += routed;
}

#[cfg(not(test))]
const fn record_miss(_state: &mut CacheState, _ran_all_apart: bool, _routed: usize) {}

thread_local! {
    static CACHE: RefCell<CacheState> = const { RefCell::new(CacheState::new()) };
}

fn box_key(card: &MapBox) -> BoxKey {
    BoxKey {
        x: card.x,
        y: card.y,
        width: card.width,
        height: card.height,
        is_folder: card
            .card
            .as_ref()
            .is_some_and(|c| c.border == FlowBorder::Folder),
    }
}

const fn link_rank(link: &MapLink) -> Rank {
    match link.style {
        FlowStyle::Default | FlowStyle::Muted => Rank::Plain,
        _ if !link.tree => Rank::BetweenCards,
        _ => Rank::Styled,
    }
}

const fn link_key(link: &MapLink, theme: &UiTheme) -> LinkKey {
    LinkKey {
        from: link.from,
        to: link.to,
        rank: link_rank(link),
        color: link_color(link.style, theme),
    }
}

/// Computes Tier 1 state: all non-beside links and `all_apart` beside routes,
/// independent of which card is selected.
fn build_tier1(map: &MapLayout, theme: &UiTheme) -> (Tier1Entry, bool) {
    let mut pipes = Pipes::new(map);
    // Those with a style between two cards go last: they keep off the others.
    let mut beside: BTreeMap<usize, Vec<&MapLink>> = BTreeMap::new();
    for link in &map.links {
        let Some((from, to)) = ends(map, link) else {
            continue;
        };
        let rank = link_rank(link);
        if rank == Rank::BetweenCards {
            beside.entry(link.from).or_default().push(link);
            continue;
        }
        pipes.link(from, to, rank, link_color(link.style, theme));
    }

    let mut beside: Vec<Vec<&MapLink>> = beside.into_values().collect();
    if beside.is_empty() {
        let (cells, joints, gaps) = pipes.into_parts();
        let entry = Tier1Entry {
            cells: Rc::new(cells),
            joints: Rc::new(joints),
            gaps,
            own: Vec::new(),
            left_out: Vec::new(),
            beside_groups: Vec::new(),
        };
        return (entry, false);
    }

    sort_beside(map, &mut beside);
    let mut groups: Vec<Vec<Link<'_>>> = Vec::with_capacity(beside.len());
    let mut beside_groups: BesideGroups = Vec::with_capacity(beside.len());
    for links in &beside {
        let mut group = Vec::with_capacity(links.len());
        let mut meta = Vec::with_capacity(links.len());
        for link in links {
            if let Some((from, to)) = ends(map, link) {
                let color = link_color(link.style, theme);
                group.push((from, to, color));
                meta.push((link.from, link.to, color));
            }
        }
        groups.push(group);
        beside_groups.push(meta);
    }

    let found = pipes.all_apart(&groups);
    let (_, _, gaps) = pipes.into_parts();
    let entry = Tier1Entry {
        cells: Rc::new(found.cells),
        joints: Rc::new(found.joints),
        gaps,
        own: found.own,
        left_out: found.left_out,
        beside_groups,
    };
    (entry, true)
}

/// Computes Tier 2 state from Tier 1 for `selected`, routing only the
/// `left_out` links connected to `selected`.
fn build_tier2(
    map: &MapLayout,
    tier1: &Tier1Entry,
    selected: Option<usize>,
) -> (Rc<Cells>, Rc<Joints>, usize) {
    let has_selected_left_out = selected.is_some()
        && tier1.left_out.iter().any(|&(group, at)| {
            let (from, to, _) = tier1.beside_groups[group][at];
            selected == Some(from) || selected == Some(to)
        });
    if !has_selected_left_out {
        return (Rc::clone(&tier1.cells), Rc::clone(&tier1.joints), 0);
    }

    let mut pipes = Pipes::from_cached(
        map,
        (*tier1.cells).clone(),
        (*tier1.joints).clone(),
        tier1.gaps.clone(),
    );
    let mut own_overrides: BTreeMap<usize, BTreeSet<(usize, usize)>> = BTreeMap::new();
    let mut routed = 0;
    for &(group, at) in &tier1.left_out {
        let (from_idx, to_idx, color) = tier1.beside_groups[group][at];
        if selected == Some(from_idx) || selected == Some(to_idx) {
            let (Some(from), Some(to)) = (map.boxes.get(from_idx), map.boxes.get(to_idx)) else {
                continue;
            };
            let own = own_overrides
                .entry(group)
                .or_insert_with(|| tier1.own[group].clone());
            pipes.route((from, to, color), (own, false));
            routed += 1;
        }
    }
    let (cells, joints, _) = pipes.into_parts();
    (Rc::new(cells), Rc::new(joints), routed)
}

/// Resolves the cached link cells and joints for `map` and `theme`.
pub(super) fn resolve_links(map: &MapLayout, theme: &UiTheme) -> (Rc<Cells>, Rc<Joints>) {
    let selected = map.boxes.iter().position(|b| b.selected);
    CACHE.with_borrow_mut(|state| {
        if let Some(entry) = state.entry.as_mut().filter(|e| e.key.matches(map, theme)) {
            if entry.tier2.selected == selected {
                let result = (
                    Rc::clone(&entry.tier2.cells),
                    Rc::clone(&entry.tier2.joints),
                );
                record_tier2_hit(state);
                return result;
            }
            let (cells, joints, routed) = build_tier2(map, &entry.tier1, selected);
            entry.tier2 = Tier2Entry {
                selected,
                cells: Rc::clone(&cells),
                joints: Rc::clone(&joints),
            };
            record_tier1_hit(state, routed);
            return (cells, joints);
        }

        let (tier1, ran_all_apart) = build_tier1(map, theme);
        let (cells, joints, routed) = build_tier2(map, &tier1, selected);
        record_miss(state, ran_all_apart, routed);
        state.entry = Some(CacheEntry {
            key: Tier1Key::from_map(map, theme),
            tier1,
            tier2: Tier2Entry {
                selected,
                cells: Rc::clone(&cells),
                joints: Rc::clone(&joints),
            },
        });
        (cells, joints)
    })
}

/// Clears the thread-local link cache and resets test counters.
#[cfg(test)]
pub(super) fn reset_cache() {
    CACHE.with_borrow_mut(|state| {
        *state = CacheState::new();
    });
}

/// Returns the current thread-local cache hit and routing counters.
#[cfg(test)]
pub(super) fn cache_stats() -> CacheStats {
    CACHE.with_borrow(|state| state.stats)
}

#[cfg(test)]
#[path = "card_links_cache_tests.rs"]
mod tests;
