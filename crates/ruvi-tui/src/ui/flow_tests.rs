//! Render snapshot tests for the theme-only `ui/flow` TUI overlay.

use ruvi_core::flow::{
    FlowActionState, FlowEdgeState, FlowNodeKind, FlowNodeState, FlowOpenSpec, FlowStore,
    FlowTarget, FlowViewMode,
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
    };
    let risk = FlowNodeState {
        id: "risk".into(),
        title: "Bypass Bug".into(),
        body: "Empty alg header bypasses check.".into(),
        kind: FlowNodeKind::Risk,
        target: FlowTarget::None,
        actions: Vec::new(),
    };
    let question = FlowNodeState {
        id: "ok".into(),
        title: "Allow User".into(),
        body: "Should admin skip rate limit?".into(),
        kind: FlowNodeKind::Question,
        target: FlowTarget::None,
        actions: Vec::new(),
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
                    },
                    FlowEdgeState {
                        from: "entry".into(),
                        to: "ok".into(),
                        label: Some("valid".into()),
                    },
                ],
                active: Some("entry".into()),
                mode: FlowViewMode::Step,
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
