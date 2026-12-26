//! Render tests for the theme-only `ui/flow` step card and map tab.

use crate::tui::FrameSerializer;
use crate::ui::PluginRole;
use crate::ui::selection::SELECTION_GLYPH;
use ruvi_core::flow::map::{MapLayout, MapPlacement, MapSizes, MapView};
use ruvi_core::flow::{
    FlowActionState, FlowEdgeState, FlowFilterState, FlowNodeKind, FlowNodeState, FlowOpenSpec,
    FlowStore, FlowStyle, FlowTarget, FlowViewMode,
};
use ruvi_core::layout::Rect;

use super::*;

fn sample_store() -> FlowStore {
    let mut store = FlowStore::new();
    let entry = FlowNodeState {
        id: "entry".into(),
        title: "Verify Auth".into(),
        body: "Checks JWT signature before routing.".into(),
        kind: FlowNodeKind::Explain,
        target: FlowTarget::None,
        actions: vec![FlowActionState {
            id: "reply".into(),
            label: "Reply".into(),
            key: Some('r'),
            input: true,
            placeholder: Some("Ask AI...".into()),
            section: None,
        }],
        group: None,
        tags: Vec::new(),
        card: None,
    };
    let risk = FlowNodeState {
        id: "risk".into(),
        title: "Bypass Bug".into(),
        body: "Empty alg header bypasses check.".into(),
        kind: FlowNodeKind::Risk,
        target: FlowTarget::None,
        actions: Vec::new(),
        group: None,
        tags: Vec::new(),
        card: None,
    };
    let question = FlowNodeState {
        id: "ok".into(),
        title: "Allow User".into(),
        body: "Should admin skip rate limit?".into(),
        kind: FlowNodeKind::Question,
        target: FlowTarget::None,
        actions: Vec::new(),
        group: None,
        tags: Vec::new(),
        card: None,
    };
    store
        .open(
            "codeguide",
            FlowOpenSpec {
                title: Some("Auth Flow".into()),
                nodes: vec![entry, risk, question],
                edges: vec![
                    FlowEdgeState {
                        from: "entry".into(),
                        to: "risk".into(),
                        label: Some("invalid".into()),
                        tags: Vec::new(),
                        style: FlowStyle::Default,
                    },
                    FlowEdgeState {
                        from: "entry".into(),
                        to: "ok".into(),
                        label: Some("valid".into()),
                        tags: Vec::new(),
                        style: FlowStyle::Default,
                    },
                ],
                active: Some("entry".into()),
                mode: FlowViewMode::Step,
                ..FlowOpenSpec::default()
            },
        )
        .unwrap();
    store
}

fn grid_text(grid: &CellGrid) -> String {
    (0..grid.height())
        .map(|r| grid.row_text(r))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn step_mode_renders_card_with_branches_actions_and_inline_input() {
    let mut store = sample_store();
    let session = store.active_mut().unwrap();
    session.trigger_action_key('r');
    for ch in ['w', 'h', 'y', '?'] {
        session.input_insert_char(ch);
    }
    let snap = store.active_snapshot().unwrap();
    let theme = UiTheme::default();
    let mut grid = CellGrid::new(90, 24);
    render_flow(&snap, &mut grid, &theme);
    let text = grid_text(&grid);
    assert!(text.contains("Plugin codeguide: Auth Flow"), "{text}");
    assert!(text.contains("[explain]"), "{text}");
    assert!(text.contains("Verify Auth"), "{text}");
    assert!(text.contains("1: invalid"), "{text}");
    assert!(text.contains("2: valid"), "{text}");
    assert!(text.contains("> why?"), "{text}");
    assert!(text.contains("[r] Reply"), "{text}");
    assert!(text.contains("[m] Map"), "{text}");
    assert!(text.contains("[q] Close"), "{text}");
}

/// Sizes for map layouts in these tests.
const SIZES: MapSizes = MapSizes {
    textwidth: 40,
    view: (100, 30),
    line_detour: 30,
};

fn draw_map(store: &FlowStore, (w, h): (u16, u16)) -> (CellGrid, MapLayout, MapPlacement, Rect) {
    let session = store.active().unwrap();
    let view = MapView::default();
    let map = view.layout(session, SIZES);
    let area = Rect {
        row: 0,
        col: 0,
        width: w,
        height: h,
    };
    let canvas = map_canvas(area);
    let placement = view.placement(
        &map,
        (usize::from(canvas.width), usize::from(canvas.height)),
    );
    let mut grid = CellGrid::new(w, h);
    render_map_tab(
        &session.snapshot(),
        &map,
        placement,
        area,
        &mut grid,
        &UiTheme::default(),
    );
    (grid, map, placement, area)
}

fn find(grid: &CellGrid, text: &str) -> Option<(u16, u16)> {
    (0..grid.height()).find_map(|r| {
        let line = grid.row_text(r);
        line.find(text)
            .map(|c| (u16::try_from(line[..c].chars().count()).unwrap(), r))
    })
}

/// The map tab shows the flow's title on top, then the boxes left to
/// right with the solid line on their left edge in the node's tone, the
/// selected box on its own background, and the links forking into arrows.
#[test]
fn the_map_tab_draws_boxes_and_links_in_theme_colors() {
    let store = sample_store();
    let theme = UiTheme::default();
    let (grid, map, placement, area) = draw_map(&store, (90, 20));
    let text = grid_text(&grid);
    assert!(
        grid.row_text(0).starts_with("Plugin codeguide: Auth Flow"),
        "{text}"
    );
    for title in ["Verify Auth", "Bypass Bug", "Allow User"] {
        assert!(text.contains(title), "{text}");
    }
    assert!(text.contains('┃') && text.contains('▸'), "{text}");
    assert!(text.contains('┌') && text.contains('┴'), "a fork: {text}");
    let (col, row) = find(&grid, "Bypass Bug").unwrap();
    let line = grid.get(row, col - 3).unwrap();
    assert_eq!(grid.resolve_grapheme(&line.grapheme), "┃");
    assert_eq!(
        line.fg,
        theme.plugin_fg(PluginRole::Error),
        "a risk node's line"
    );
    let (col, row) = find(&grid, "Verify Auth").unwrap();
    assert_eq!(grid.get(row, col).unwrap().bg, theme.map.selected_bg);
    assert_eq!(
        hit_test_map_tab(
            &store.active_snapshot().unwrap(),
            &map,
            placement,
            area,
            (col, row)
        ),
        Some(FlowMapHit::Node("entry"))
    );
}

/// A selected box keeps its kind's color on its left line, so a risk stays
/// red while it is read; the selection shows in its background and title.
#[test]
fn a_selected_box_keeps_its_kinds_color() {
    let mut store = sample_store();
    let theme = UiTheme::default();
    let mut view = MapView::default();
    assert!(view.select(store.active_mut().unwrap(), "risk"));
    let session = store.active().unwrap();
    let map = view.layout(session, SIZES);
    let area = Rect {
        row: 0,
        col: 0,
        width: 90,
        height: 20,
    };
    let canvas = map_canvas(area);
    let size = (usize::from(canvas.width), usize::from(canvas.height));
    let placement = view.placement(&map, size);
    let mut grid = CellGrid::new(area.width, area.height);
    render_map_tab(
        &session.snapshot(),
        &map,
        placement,
        area,
        &mut grid,
        &theme,
    );
    let (col, row) = find(&grid, "Bypass Bug").unwrap();
    let line = grid.get(row, col - 3).unwrap();
    assert_eq!(line.fg, theme.plugin_fg(PluginRole::Error));
    assert_eq!(line.bg, theme.map.selected_bg);
    assert_eq!(grid.get(row, col).unwrap().fg, theme.map.selected_fg);
}

/// Tiny screens draw what fits and never panic.
#[test]
fn tiny_terminal_never_panics() {
    let store = sample_store();
    let snap = store.active_snapshot().unwrap();
    let theme = UiTheme::default();
    for (w, h) in [(0, 0), (5, 3), (19, 5)] {
        let mut grid = CellGrid::new(w, h);
        render_flow(&snap, &mut grid, &theme);
        let (grid, map, placement, area) = draw_map(&store, (w, h));
        let _ = grid;
        assert_eq!(hit_test_map_tab(&snap, &map, placement, area, (0, h)), None);
    }
}

/// The layer filter pills sit after the title and switch the filter when
/// clicked; boxes the filter leaves out are dimmed.
#[test]
fn the_filter_pills_sit_after_the_title() {
    let mut store = sample_store();
    let session = store.active_mut().unwrap();
    session.filters = vec![FlowFilterState {
        id: "t0".into(),
        label: "Tier 0".into(),
        style: FlowStyle::Ok,
    }];
    session.nodes[1].tags = vec!["t0".into()];
    session.active_filter = Some("t0".into());
    let (grid, map, placement, area) = draw_map(&store, (90, 20));
    let (col, row) = find(&grid, "[All]").expect("pills drawn");
    assert_eq!(row, 0);
    let snap = store.active_snapshot().unwrap();
    assert_eq!(
        hit_test_map_tab(&snap, &map, placement, area, (col + 1, row)),
        Some(FlowMapHit::Filter(None))
    );
    assert!(map.find("ok").unwrap().dimmed);
    assert!(!map.find("risk").unwrap().dimmed);
}

/// A group box with a risk among its nodes draws its line in the risk's
/// color, whatever the plugin says.
#[test]
fn a_group_with_a_risk_draws_red() {
    let mut store = sample_store();
    let session = store.active_mut().unwrap();
    for n in &mut session.nodes[1..] {
        n.group = Some("Checks".into());
    }
    let theme = UiTheme::default();
    let (grid, _, _, _) = draw_map(&store, (90, 20));
    let (col, row) = find(&grid, "Checks").unwrap();
    assert_eq!(
        grid.get(row, col - 3).unwrap().fg,
        theme.plugin_fg(PluginRole::Error)
    );
}

#[test]
fn selected_box_emits_selection_glyph_and_marked_modifier() {
    let mut store = sample_store();
    let session = store.active_mut().unwrap();
    for n in &mut session.nodes[1..] {
        n.group = Some("Checks".into());
    }
    let mut view = MapView::default();
    assert!(view.select(store.active_mut().unwrap(), "risk"));
    assert!(view.zoom_out(store.active().unwrap()));
    let session = store.active().unwrap();
    let map = view.layout(session, SIZES);
    let area = Rect {
        row: 0,
        col: 0,
        width: 90,
        height: 20,
    };
    let canvas = map_canvas(area);
    let placement = view.placement(
        &map,
        (usize::from(canvas.width), usize::from(canvas.height)),
    );
    let mut grid = CellGrid::new(area.width, area.height);
    let theme = UiTheme::default();
    render_map_tab(
        &session.snapshot(),
        &map,
        placement,
        area,
        &mut grid,
        &theme,
    );

    let (col, row) = find(&grid, "Checks").unwrap();
    let marker = grid.get(row, col - 2).unwrap();
    assert_eq!(grid.resolve_grapheme(&marker.grapheme), SELECTION_GLYPH);
    assert_eq!(marker.fg, theme.dialog_key_fg);
    assert!(marker.modifiers.contains(CellModifiers::BOLD));
    assert!(marker.modifiers.contains(CellModifiers::MARKED));
    let gap = grid.get(row, col - 1).unwrap();
    assert_eq!(grid.resolve_grapheme(&gap.grapheme), " ", "room after it");

    let border = grid.get(row, col - 3).unwrap();
    assert!(border.modifiers.contains(CellModifiers::MARKED));

    let title = grid.get(row, col).unwrap();
    assert!(title.modifiers.contains(CellModifiers::BOLD));
    assert!(title.modifiers.contains(CellModifiers::MARKED));

    let count_text = ruvi_core::flow::map::hidden_label(2);
    let (count_col, count_row) = find(&grid, &count_text).unwrap();
    let count_cell = grid.get(count_row, count_col).unwrap();
    assert!(count_cell.modifiers.contains(CellModifiers::BOLD));
    assert!(count_cell.modifiers.contains(CellModifiers::MARKED));
}

#[test]
fn dimmed_nodes_and_links_use_dim_modifier_dashed_border_and_readable_fg() {
    let mut store = sample_store();
    let session = store.active_mut().unwrap();
    session.filters = vec![FlowFilterState {
        id: "t0".into(),
        label: "Tier 0".into(),
        style: FlowStyle::Ok,
    }];
    session.nodes[1].tags = vec!["t0".into()];
    session.active_filter = Some("t0".into());

    let theme = UiTheme::default();
    let (grid, map, _, _) = draw_map(&store, (90, 20));
    assert!(map.find("ok").unwrap().dimmed);
    assert!(map.find("entry").unwrap().selected);
    assert!(map.find("entry").unwrap().dimmed);

    // Unselected dimmed node: dashed border, DIM modifier, readable theme.fg.
    let (col, row) = find(&grid, "Allow User").unwrap();
    let border = grid.get(row, col - 3).unwrap();
    assert_eq!(grid.resolve_grapheme(&border.grapheme), "┆");
    assert!(border.modifiers.contains(CellModifiers::DIM));
    let title = grid.get(row, col).unwrap();
    assert_eq!(title.fg, theme.fg);
    assert!(title.modifiers.contains(CellModifiers::DIM));

    // Selected + dimmed node: keeps focus marker and MARKED | BOLD visible.
    let (sel_col, sel_row) = find(&grid, "Verify Auth").unwrap();
    let sel_border = grid.get(sel_row, sel_col - 3).unwrap();
    assert_eq!(grid.resolve_grapheme(&sel_border.grapheme), "┆");
    assert!(sel_border.modifiers.contains(CellModifiers::MARKED));
    let sel_marker = grid.get(sel_row, sel_col - 2).unwrap();
    assert_eq!(grid.resolve_grapheme(&sel_marker.grapheme), SELECTION_GLYPH);
    assert!(sel_marker.modifiers.contains(CellModifiers::MARKED));
    let sel_title = grid.get(sel_row, sel_col).unwrap();
    assert!(sel_title.modifiers.contains(CellModifiers::BOLD));
    assert!(sel_title.modifiers.contains(CellModifiers::MARKED));
    assert!(!sel_title.modifiers.contains(CellModifiers::DIM));

    // Dimmed tree link arrow entering "Allow User" has DIM modifier.
    let arrow = grid.get(row, col - 4).unwrap();
    assert_eq!(grid.resolve_grapheme(&arrow.grapheme), "▸");
    assert!(arrow.modifiers.contains(CellModifiers::DIM));
}

#[test]
fn active_filter_pill_renders_marker_and_aligns_hit_testing() {
    let mut store = sample_store();
    let session = store.active_mut().unwrap();
    session.filters = vec![FlowFilterState {
        id: "t0".into(),
        label: "Tier 0".into(),
        style: FlowStyle::Risk,
    }];
    session.nodes[1].tags = vec!["t0".into()];
    session.active_filter = Some("t0".into());

    let theme = UiTheme::default();
    let (grid, map, placement, area) = draw_map(&store, (90, 20));
    let pill_text = "[❯ Tier 0]";
    let (col, row) = find(&grid, pill_text).expect("active pill rendered with marker");
    assert_eq!(row, 0);

    let glyph = grid.get(row, col + 1).unwrap();
    assert_eq!(grid.resolve_grapheme(&glyph.grapheme), SELECTION_GLYPH);
    assert_eq!(glyph.fg, theme.dialog_key_fg);
    assert_eq!(glyph.bg, theme.dialog_selected_bg);
    assert!(glyph.modifiers.contains(CellModifiers::BOLD));
    assert!(glyph.modifiers.contains(CellModifiers::MARKED));

    let label = grid.get(row, col + 3).unwrap();
    assert_eq!(label.fg, theme.fg);
    assert_eq!(label.bg, theme.dialog_selected_bg);
    assert!(label.modifiers.contains(CellModifiers::BOLD));
    assert!(label.modifiers.contains(CellModifiers::MARKED));

    let snap = store.active_snapshot().unwrap();
    let pill_w = u16::try_from(pill_text.chars().count()).unwrap();
    for offset in 0..pill_w {
        assert_eq!(
            hit_test_map_tab(&snap, &map, placement, area, (col + offset, row)),
            Some(FlowMapHit::Filter(Some("t0")))
        );
    }
    assert_eq!(
        hit_test_map_tab(&snap, &map, placement, area, (col + pill_w, row)),
        None
    );

    // Narrow header: active pill skipped cleanly when it does not fit.
    let (narrow_grid, narrow_map, narrow_placement, narrow_area) = draw_map(&store, (36, 10));
    assert!(find(&narrow_grid, "[All]").is_some());
    assert!(find(&narrow_grid, pill_text).is_none());
    assert_eq!(
        hit_test_map_tab(&snap, &narrow_map, narrow_placement, narrow_area, (35, 0)),
        None
    );
}

#[test]
fn no_color_serializer_distinguishes_selected_and_dimmed_map_states() {
    let mut store = sample_store();
    let session = store.active_mut().unwrap();
    session.filters = vec![FlowFilterState {
        id: "t0".into(),
        label: "Tier 0".into(),
        style: FlowStyle::Ok,
    }];
    session.nodes[1].tags = vec!["t0".into()];
    session.active_filter = Some("t0".into());

    let (grid, _, _, _) = draw_map(&store, (90, 20));
    let mut serializer = FrameSerializer::with_no_color(true);
    let raw = String::from_utf8(serializer.serialize(&grid).to_vec()).unwrap();

    assert!(raw.contains("\x1b[7m"), "selected cells emit reverse video");
    assert!(raw.contains("\x1b[2m"), "dimmed cells emit SGR dim");
    assert!(raw.contains(SELECTION_GLYPH), "selection glyph preserved");
    assert!(raw.contains('┆'), "dashed dimmed border preserved");
    assert!(!raw.contains("\x1b[38;"), "no foreground color escapes");
    assert!(!raw.contains("\x1b[48;"), "no background color escapes");
}
