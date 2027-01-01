use std::time::Instant;

use ruvi_core::flow::map::{MapBox, MapBoxKind, MapLayout, MapLink, MapPlacement};
use ruvi_core::flow::{FlowBorder, FlowCardState, FlowNodeKind, FlowStyle};
use ruvi_core::layout::Rect;

use crate::ui::grid::{CellGrid, Color};
use crate::ui::render::UiTheme;

use super::super::card_links::draw_links;
use super::super::map::Canvas;
use super::*;

fn make_box(id: usize, (x, y, width, height): (usize, usize, usize, usize)) -> MapBox {
    MapBox {
        id: id.to_string(),
        title: String::new(),
        note: Vec::new(),
        body: Vec::new(),
        kind: MapBoxKind::Node(FlowNodeKind::Explain),
        x,
        y,
        width,
        height,
        selected: false,
        dimmed: false,
        row_end: None,
        is_label: false,
        mark: None,
        style: FlowStyle::Default,
        card: None,
    }
}

/// Crowded map matching `card_beside_tests::crowded`, where cards 9 and 12
/// have `left_out` links.
fn crowded_map() -> MapLayout {
    let places = [
        (36, 39, 28, 5),
        (36, 29, 28, 4),
        (4, 39, 28, 4),
        (68, 39, 28, 4),
        (36, 49, 28, 4),
        (68, 29, 28, 4),
        (68, 49, 28, 4),
        (68, 8, 28, 7),
        (4, 18, 28, 7),
        (68, 18, 28, 7),
        (4, 28, 28, 7),
        (4, 48, 28, 7),
        (68, 58, 28, 7),
    ];
    let boxes = places
        .into_iter()
        .enumerate()
        .map(|(id, p)| make_box(id, p))
        .collect();
    let mut links: Vec<MapLink> = (1..7)
        .map(|team| MapLink {
            from: 0,
            to: team,
            tree: true,
            label: None,
            style: FlowStyle::Default,
            dimmed: false,
        })
        .collect();
    let goals = [
        (7, [3, 6]),
        (8, [1, 2]),
        (9, [2, 5]),
        (10, [1, 3]),
        (11, [3, 4]),
        (12, [1, 4]),
    ];
    for (goal, teams) in goals {
        for team in teams {
            links.push(MapLink {
                from: goal,
                to: team,
                tree: false,
                label: None,
                style: FlowStyle::Accent,
                dimmed: false,
            });
        }
    }
    MapLayout {
        width: 100,
        height: 70,
        boxes,
        links,
        line_detour: 30,
        ..MapLayout::default()
    }
}

fn render_grid(map: &MapLayout, theme: &UiTheme) -> CellGrid {
    let area = Rect {
        row: 0,
        col: 0,
        width: u16::try_from(map.width).unwrap_or(120),
        height: u16::try_from(map.height).unwrap_or(70),
    };
    let canvas = Canvas {
        rect: area,
        placement: MapPlacement::at((0, 0)),
    };
    let mut grid = CellGrid::new(area.width, area.height);
    let _ = draw_links(map, canvas, &mut grid, theme);
    grid
}

fn assert_grids_equal(left: &CellGrid, right: &CellGrid) {
    assert_eq!(left.width(), right.width());
    assert_eq!(left.height(), right.height());
    for row in 0..left.height() {
        for col in 0..left.width() {
            let a = left.get(row, col);
            let b = right.get(row, col);
            assert_eq!(
                a.map(|c| (&c.grapheme, c.fg, c.bg, c.modifiers)),
                b.map(|c| (&c.grapheme, c.fg, c.bg, c.modifiers)),
                "cell mismatch at ({row}, {col})"
            );
        }
    }
}

#[test]
fn repeated_draw_hits_tier2_and_selection_change_hits_tier1() {
    reset_cache();
    let mut map = crowded_map();
    map.boxes[9].selected = true;
    let theme = UiTheme::default();

    // First draw: full cache miss.
    let first = render_grid(&map, &theme);
    let after_first = cache_stats();
    assert_eq!(after_first.misses, 1);
    assert_eq!(after_first.pipes_new_calls, 1);
    assert_eq!(after_first.all_apart_calls, 1);
    assert_eq!(after_first.tier1_hits, 0);
    assert_eq!(after_first.tier2_hits, 0);
    assert!(after_first.selected_route_calls > 0);

    // Second draw with identical map, theme, and selection: Tier 2 hit, zero routing.
    let second = render_grid(&map, &theme);
    let after_second = cache_stats();
    assert_eq!(after_second.misses, 1);
    assert_eq!(after_second.pipes_new_calls, 1);
    assert_eq!(after_second.all_apart_calls, 1);
    assert_eq!(after_second.tier1_hits, 0);
    assert_eq!(after_second.tier2_hits, 1);
    assert_eq!(
        after_second.selected_route_calls,
        after_first.selected_route_calls
    );
    assert_grids_equal(&first, &second);

    // Changing only `selected` to another card with `left_out` links: Tier 1 hit.
    map.boxes[9].selected = false;
    map.boxes[12].selected = true;
    let third = render_grid(&map, &theme);
    let after_third = cache_stats();
    assert_eq!(after_third.misses, 1);
    assert_eq!(after_third.pipes_new_calls, 1);
    assert_eq!(after_third.all_apart_calls, 1);
    assert_eq!(after_third.tier1_hits, 1);
    assert_eq!(after_third.tier2_hits, 1);
    assert!(after_third.selected_route_calls > after_second.selected_route_calls);

    // Repeating with the new selection hits Tier 2 again.
    let fourth = render_grid(&map, &theme);
    let after_fourth = cache_stats();
    assert_eq!(after_fourth.tier2_hits, 2);
    assert_eq!(
        after_fourth.selected_route_calls,
        after_third.selected_route_calls
    );
    assert_grids_equal(&third, &fourth);

    // Output matches a fresh uncached draw.
    reset_cache();
    let uncached = render_grid(&map, &theme);
    assert_grids_equal(&third, &uncached);
}

#[test]
fn geometry_style_detour_folder_and_theme_changes_invalidate_cache() {
    let base_map = crowded_map();
    let base_theme = UiTheme::default();

    let check_invalidation = |mutated_map: &MapLayout, mutated_theme: &UiTheme, label: &str| {
        reset_cache();
        let _ = render_grid(&base_map, &base_theme);
        let before = cache_stats().misses;
        let cached = render_grid(mutated_map, mutated_theme);
        let after = cache_stats().misses;
        assert_eq!(after, before + 1, "expected cache miss for {label}");
        reset_cache();
        let uncached = render_grid(mutated_map, mutated_theme);
        assert_grids_equal(&cached, &uncached);
    };

    let mut moved = base_map.clone();
    moved.boxes[7].y += 1;
    check_invalidation(&moved, &base_theme, "card position");

    let mut styled = base_map.clone();
    styled.links[0].style = FlowStyle::Warn;
    check_invalidation(&styled, &base_theme, "link style");

    let mut detour = base_map.clone();
    detour.line_detour = 10;
    check_invalidation(&detour, &base_theme, "line_detour");

    let mut folder = base_map.clone();
    folder.boxes[1].card = Some(FlowCardState {
        border: FlowBorder::Folder,
        ..FlowCardState::default()
    });
    check_invalidation(&folder, &base_theme, "folder border flag");

    let mut other_theme = base_theme.clone();
    other_theme.map.link_fg = Color::Rgb(11, 22, 33);
    check_invalidation(&base_map, &other_theme, "theme link color");
}

#[test]
#[ignore = "manual release benchmark"]
fn bench_draw_links_400_cards() {
    let mut map = crowded_map();
    let card = map.boxes[0].clone();
    let place = |id: usize| MapBox {
        id: id.to_string(),
        x: 4 + id % 20 * 32,
        y: 2 + id / 20 * 9,
        ..card.clone()
    };
    map.boxes = (0..400).map(place).collect();
    (map.width, map.height) = (650, 190);
    let link = |from: usize, step: usize| MapLink {
        from,
        to: (from + step) % 400,
        tree: false,
        label: None,
        style: FlowStyle::Accent,
        dimmed: false,
    };
    map.links = (0..400).flat_map(|n| [link(n, 187), link(n, 61)]).collect();

    // Find a card with `left_out` links so Tier 2 caches its routed overlay.
    let theme = UiTheme::default();
    reset_cache();
    let (tier1, _) = build_tier1(&map, &theme);
    assert_ne!(tier1.left_out, [] as [(usize, usize); 0]);
    let (group, at) = tier1.left_out[0];
    let (selected_card, _, _) = tier1.beside_groups[group][at];
    map.boxes[selected_card].selected = true;

    let area = Rect {
        row: 0,
        col: 0,
        width: 120,
        height: 40,
    };
    let canvas = Canvas {
        rect: area,
        placement: MapPlacement::at((0, 0)),
    };
    let mut grid = CellGrid::new(area.width, area.height);
    // Warm up Tier 1 + Tier 2.
    let _ = draw_links(&map, canvas, &mut grid, &theme);

    let frames = 50_u32;
    let start = Instant::now();
    for _ in 0..frames {
        let _ = draw_links(&map, canvas, &mut grid, &theme);
    }
    let elapsed = start.elapsed();
    let per_frame = elapsed / frames;
    eprintln!("CACHED 400-card draw_links: {frames} frames in {elapsed:?} ({per_frame:?}/frame)");
    assert_eq!(cache_stats().tier2_hits, usize::try_from(frames).unwrap());
}
