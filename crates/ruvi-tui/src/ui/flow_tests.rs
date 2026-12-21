//! Render snapshot tests for the theme-only `ui/flow` TUI overlay.

use ruvi_core::flow::{
    FlowActionState, FlowEdgeState, FlowFilterState, FlowNodeKind, FlowNodeState, FlowOpenSpec,
    FlowStore, FlowStyle, FlowTarget, FlowViewMode,
};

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
        }],
        group: None,
        tags: Vec::new(),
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

#[test]
fn map_mode_renders_boxes_edges_theme_colors_and_hit_tests() {
    let mut store = sample_store();
    store.active_mut().unwrap().toggle_mode();
    let snap = store.active_snapshot().unwrap();
    let theme = UiTheme::default();
    let mut grid = CellGrid::new(90, 26);
    render_flow(&snap, &mut grid, &theme);
    let text = grid_text(&grid);
    assert!(text.contains("Plugin codeguide: Auth Flow [Map]"), "{text}");
    assert!(text.contains('┌') && text.contains('┘'), "{text}");
    assert!(text.contains('↓'), "{text}");
    assert!(text.contains("Verify Auth"), "{text}");
    assert!(text.contains("Bypass Bug"), "{text}");
    assert!(text.contains("Allow User"), "{text}");
    assert!(text.contains("invalid"), "{text}");
    assert!(text.contains("valid"), "{text}");

    // Verify risk box uses theme.plugin_error_fg and hit-test finds "risk".
    let risk_row = (0..grid.height())
        .find(|&r| grid.row_text(r).contains("Bypass Bug"))
        .unwrap();
    let risk_col = u16::try_from(
        grid.row_text(risk_row)
            .chars()
            .position(|c| c == 'B')
            .unwrap(),
    )
    .unwrap();
    assert_eq!(
        hit_test_flow_map(&snap, 90, 26, risk_col, risk_row),
        Some("risk")
    );
    let border_cell = grid.get(risk_row, risk_col - 2).unwrap();
    assert_eq!(border_cell.fg, theme.plugin_error_fg);

    // Active box ("entry") uses dialog_selected_bg and plugin_accent_fg border.
    let entry_row = (0..grid.height())
        .find(|&r| grid.row_text(r).contains("Verify Auth"))
        .unwrap();
    let entry_col = u16::try_from(
        grid.row_text(entry_row)
            .chars()
            .position(|c| c == 'V')
            .unwrap(),
    )
    .unwrap();
    assert_eq!(
        grid.get(entry_row, entry_col).unwrap().bg,
        theme.dialog_selected_bg
    );
    assert_eq!(
        grid.get(entry_row, entry_col - 2).unwrap().fg,
        theme.plugin_accent_fg
    );
}

fn glyphs_above_down_arrows(grid: &CellGrid) -> Vec<char> {
    let rows: Vec<Vec<char>> = (0..grid.height())
        .map(|r| grid.row_text(r).chars().collect())
        .collect();
    let mut parents = Vec::new();
    for (row, cells) in rows.iter().enumerate().skip(1) {
        for (col, &cell) in cells.iter().enumerate() {
            if cell == '↓' {
                parents.push(rows[row - 1][col]);
            }
        }
    }
    parents
}

fn plain_node(id: &str, title: &str, kind: FlowNodeKind) -> FlowNodeState {
    FlowNodeState {
        id: id.into(),
        title: title.into(),
        body: String::new(),
        kind,
        target: FlowTarget::None,
        actions: Vec::new(),
        group: None,
        tags: Vec::new(),
    }
}

fn plain_edge(from: &str, to: &str, label: Option<&str>) -> FlowEdgeState {
    FlowEdgeState {
        from: from.into(),
        to: to.into(),
        label: label.map(str::to_owned),
        tags: Vec::new(),
        style: FlowStyle::Default,
    }
}

/// Every edge arrow hangs from a downward-connecting pipe glyph so forks,
/// corners and tees read as one connected line instead of a detached arrow.
#[test]
fn map_edges_bend_with_corners_into_their_arrows() {
    let mut store = sample_store();
    store.active_mut().unwrap().toggle_mode();
    let snap = store.active_snapshot().unwrap();
    let mut grid = CellGrid::new(90, 26);
    render_flow(&snap, &mut grid, &UiTheme::default());
    let parents = glyphs_above_down_arrows(&grid);
    for &above in &parents {
        assert!(
            ['┐', '┌', '┬', '│', '├', '┤', '┼'].contains(&above),
            "arrow hangs from disconnected glyph {above:?}\n{}",
            grid_text(&grid)
        );
    }
    assert_eq!(parents, ['├', '┐'], "{}", grid_text(&grid));
}

/// Verifies that drawing a bent fan-out edge before a straight-down edge from
/// the same source still merges into `├` above `risk` and `┐` above `ok`,
/// preventing draw-order overwrites from severing a branch.
#[test]
fn map_edges_merge_fork_independently_of_edge_draw_order() {
    let mut store = FlowStore::new();
    store
        .open(
            "codeguide",
            FlowOpenSpec {
                title: Some("Auth Flow".into()),
                nodes: vec![
                    plain_node("entry", "Verify Auth", FlowNodeKind::Explain),
                    plain_node("risk", "Bypass Bug", FlowNodeKind::Risk),
                    plain_node("ok", "Allow User", FlowNodeKind::Question),
                ],
                edges: vec![
                    plain_edge("entry", "ok", Some("valid")),
                    plain_edge("entry", "risk", Some("invalid")),
                ],
                active: Some("entry".into()),
                mode: FlowViewMode::Map,
                ..FlowOpenSpec::default()
            },
        )
        .unwrap();
    let snap = store.active_snapshot().unwrap();
    let mut grid = CellGrid::new(90, 26);
    render_flow(&snap, &mut grid, &UiTheme::default());
    assert_eq!(
        glyphs_above_down_arrows(&grid),
        ['├', '┐'],
        "{}",
        grid_text(&grid)
    );
}

/// Verifies that two bent edges converging from left and right into a single
/// target merge into `┬` above the target's `↓` arrow instead of overwriting
/// each other's corner.
#[test]
fn map_edges_converging_from_both_sides_merge_into_tee() {
    let mut store = FlowStore::new();
    store
        .open(
            "codeguide",
            FlowOpenSpec {
                title: Some("Join Flow".into()),
                nodes: vec![
                    plain_node("left", "Left", FlowNodeKind::Explain),
                    plain_node("right", "Right", FlowNodeKind::Explain),
                    plain_node("target", "Merge Auth Decisions", FlowNodeKind::Explain),
                ],
                edges: vec![
                    plain_edge("left", "target", None),
                    plain_edge("right", "target", None),
                ],
                active: Some("target".into()),
                mode: FlowViewMode::Map,
                ..FlowOpenSpec::default()
            },
        )
        .unwrap();
    let snap = store.active_snapshot().unwrap();
    let mut grid = CellGrid::new(90, 26);
    render_flow(&snap, &mut grid, &UiTheme::default());
    assert_eq!(
        glyphs_above_down_arrows(&grid),
        ['┬'],
        "{}",
        grid_text(&grid)
    );
}

#[test]
fn tiny_terminal_never_panics() {
    let store = sample_store();
    let snap = store.active_snapshot().unwrap();
    let theme = UiTheme::default();
    for (w, h) in [(0, 0), (5, 3), (19, 5)] {
        let mut grid = CellGrid::new(w, h);
        render_flow(&snap, &mut grid, &theme);
        assert_eq!(hit_test_flow_map(&snap, w, h, 0, 0), None);
    }
}

#[test]
fn map_mode_renders_filter_bar_groups_dimmed_nodes_legend_and_hits_pills() {
    let mut store = FlowStore::new();
    let mk = |id: &str, title: &str, group: &str, tags: &[&str]| FlowNodeState {
        id: id.into(),
        title: title.into(),
        body: String::new(),
        kind: FlowNodeKind::Explain,
        target: FlowTarget::None,
        actions: Vec::new(),
        group: Some(group.into()),
        tags: tags.iter().map(|t| (*t).to_owned()).collect(),
    };
    store
        .open(
            "harness",
            FlowOpenSpec {
                title: Some("Sandbox".into()),
                nodes: vec![
                    mk("agent", "Agent", "Zone A", &["tier-0"]),
                    mk("policy", "Policy", "Zone B", &["tier-0", "tier-1"]),
                    mk("cmd", "Console", "Zone C", &["tier-1"]),
                ],
                edges: vec![
                    FlowEdgeState {
                        from: "agent".into(),
                        to: "policy".into(),
                        label: Some("rpc".into()),
                        tags: vec!["tier-0".into()],
                        style: FlowStyle::Ok,
                    },
                    FlowEdgeState {
                        from: "policy".into(),
                        to: "cmd".into(),
                        label: Some("exec".into()),
                        tags: vec!["tier-1".into()],
                        style: FlowStyle::Info,
                    },
                ],
                active: Some("agent".into()),
                mode: FlowViewMode::Map,
                filters: vec![
                    FlowFilterState {
                        id: "tier-0".into(),
                        label: "Tier 0".into(),
                        style: FlowStyle::Ok,
                    },
                    FlowFilterState {
                        id: "tier-1".into(),
                        label: "Tier 1".into(),
                        style: FlowStyle::Info,
                    },
                ],
                active_filter: Some("tier-0".into()),
            },
        )
        .unwrap();

    let snap = store.active_snapshot().unwrap();
    let theme = UiTheme::default();
    let mut grid = CellGrid::new(96, 26);
    render_flow(&snap, &mut grid, &theme);
    let text = grid_text(&grid);
    assert!(text.contains("[All]"), "{text}");
    assert!(text.contains("[Tier 0]"), "{text}");
    assert!(text.contains("[Tier 1]"), "{text}");
    assert!(text.contains("Zone A"), "{text}");
    assert!(text.contains("[Tab] Layer"), "{text}");

    // Non-matching node ("Console") is dimmed using theme.plugin_muted_fg.
    let cmd_row = (0..grid.height())
        .find(|&r| grid.row_text(r).contains("Console"))
        .unwrap();
    let cmd_col = u16::try_from(
        grid.row_text(cmd_row)
            .chars()
            .position(|c| c == 'C')
            .unwrap(),
    )
    .unwrap();
    assert_eq!(
        grid.get(cmd_row, cmd_col).unwrap().fg,
        theme.plugin_muted_fg
    );

    // Clicking the [Tier 1] pill returns FlowMapHit::Filter(Some("tier-1")).
    let filter_row = (0..grid.height())
        .find(|&r| grid.row_text(r).contains("[Tier 1]"))
        .unwrap();
    let pill_col = u16::try_from(grid.row_text(filter_row).find("[Tier 1]").unwrap() + 1).unwrap();
    assert_eq!(
        hit_test_flow_map_target(&snap, 96, 26, pill_col, filter_row),
        Some(FlowMapHit::Filter(Some("tier-1")))
    );
}
