use std::path::Path;
use std::sync::Arc;

use ruvi_core::editor::{EditorState, FloatId, TabId};
use ruvi_core::overlays::{DialogChoice, DialogSnapshot};
use ruvi_core::packages::manager::Wanted;
use ruvi_modal::{KeyCode, KeyModifiers, KeyPress, ModalEngine};
use ruvi_protocols::plugin::{
    FlowAction, FlowEdge, FlowLayout, FlowNode, FlowNodeKind, FlowStyle, FlowTarget, FlowViewMode,
    Span, UiFlowOpenParams, View,
};

use super::*;
use crate::config::XdgPaths;
use crate::external_plugins::views::{self as plugin_views, PluginViews, ViewSizes};
use crate::external_plugins::{PendingItem, PendingTarget};
use crate::features::file_tree::{self, FileTree};
use crate::features::packages::{self, Packages};
use crate::features::picker::{self, Picker};

const PLUGIN: &str = "demo";

fn plain(code: KeyCode) -> KeyPress {
    KeyPress::new(code, KeyModifiers::NONE)
}

fn ch(c: char) -> KeyPress {
    plain(KeyCode::Char(c))
}

fn screen_text(grid: &CellGrid) -> String {
    (0..grid.height())
        .map(|r| grid.row_text(r) + "\n")
        .collect()
}

fn sample_flow_params(mode: FlowViewMode) -> UiFlowOpenParams {
    UiFlowOpenParams {
        title: Some("Deploy Flow".to_owned()),
        nodes: vec![
            FlowNode {
                id: "n1".to_owned(),
                title: "Step One".to_owned(),
                body: "Inspect build artifacts.".to_owned(),
                kind: FlowNodeKind::default(),
                target: FlowTarget::None,
                actions: vec![
                    FlowAction {
                        id: "approve".to_owned(),
                        label: "Approve".to_owned(),
                        key: Some('a'),
                        input: false,
                        placeholder: None,
                        section: None,
                    },
                    FlowAction {
                        id: "note".to_owned(),
                        label: "Add note".to_owned(),
                        key: Some('i'),
                        input: true,
                        placeholder: Some("Write a note".to_owned()),
                        section: None,
                    },
                ],
                group: None,
                tags: Vec::new(),
                card: None,
            },
            FlowNode {
                id: "n2".to_owned(),
                title: "Step Two".to_owned(),
                body: "Ship to production.".to_owned(),
                kind: FlowNodeKind::default(),
                target: FlowTarget::None,
                actions: Vec::new(),
                group: None,
                tags: Vec::new(),
                card: None,
            },
        ],
        edges: vec![FlowEdge {
            from: "n1".to_owned(),
            to: "n2".to_owned(),
            label: Some("next".to_owned()),
            tags: Vec::new(),
            style: FlowStyle::Default,
        }],
        active: Some("n1".to_owned()),
        mode,
        filters: Vec::new(),
        active_filter: None,
        groups: Vec::new(),
        layout: FlowLayout::default(),
        summary: Vec::new(),
        back: false,
    }
}

fn open_map_tab() -> (PluginUi, EditorState) {
    let mut ui = PluginUi::default();
    let mut editor = EditorState::new();
    let _ = editor.compute_tab_layout(80, 24);
    ui.flows
        .handle_open(PLUGIN, sample_flow_params(FlowViewMode::Map))
        .unwrap();
    let _ = ui.maps.sync(&mut ui.flows, &ui.reviews, &mut editor);
    let _ = editor.compute_tab_layout(80, 24);
    assert!(ui.in_map_tab(&editor));
    (ui, editor)
}

fn open_step_flow() -> (PluginUi, EditorState) {
    let mut ui = PluginUi::default();
    let editor = EditorState::new();
    let _ = editor.compute_tab_layout(80, 24);
    ui.flows
        .handle_open(PLUGIN, sample_flow_params(FlowViewMode::Step))
        .unwrap();
    let _ = editor.compute_tab_layout(80, 24);
    assert!(ui.step_card_here(&editor));
    (ui, editor)
}

fn host_with_picker(tab: TabId) -> PluginHost {
    let mut plugins = PluginHost::new();
    plugins.register(picker::plugin_spec(
        std::env::temp_dir(),
        false,
        picker::Hooks::default(),
    ));
    assert!(plugins.load(picker::PLUGIN_NAME));
    plugins
        .get_mut::<Picker>()
        .unwrap()
        .open_pending(vec![PendingItem {
            target: PendingTarget::Block {
                tab: TabId(tab.0),
                block: 1,
            },
            kind: "question".to_owned(),
            text: "Which crate?".to_owned(),
            place: "demo".to_owned(),
            on_map: false,
        }]);
    assert!(plugins.has_focus());
    plugins
}

fn host_with_packages(base: &Path) -> PluginHost {
    let mut plugins = PluginHost::new();
    let paths = XdgPaths {
        config_dir: base.join("config"),
        data_dir: base.join("data"),
        state_dir: base.join("state"),
    };
    let hooks = packages::Hooks {
        wake: Arc::new(|| {}),
        on_changed: Arc::new(|_| {}),
        on_progress: Arc::new(|_| {}),
    };
    plugins.register(packages::plugin_spec(paths, Wanted::default(), hooks));
    assert!(plugins.load(packages::PLUGIN_NAME));
    plugins.get_mut::<Packages>().unwrap().open();
    assert!(plugins.has_focus());
    plugins
}

fn host_with_file_tree(dir: &Path) -> PluginHost {
    let mut plugins = PluginHost::new();
    plugins.register(file_tree::plugin_spec(dir.to_path_buf(), FloatId(1), false));
    assert!(plugins.load(file_tree::PLUGIN_NAME));
    plugins.get_mut::<FileTree>().unwrap().open(None);
    assert!(plugins.has_focus());
    plugins
}

fn host_with_plugin_views() -> PluginHost {
    let mut plugins = PluginHost::new();
    plugins.register(plugin_views::plugin_spec(ViewSizes {
        float_width: 60,
        float_height: 70,
        panel_width: 40,
        panel_height: 40,
    }));
    assert!(plugins.load(plugin_views::PLUGIN_NAME));
    let view = View {
        title: Some("Inspector".to_owned()),
        lines: vec![vec![Span {
            text: "PluginViewMarker".to_owned(),
            ..Span::default()
        }]],
        list: true,
        ..View::default()
    };
    plugins
        .get_mut::<PluginViews>()
        .unwrap()
        .open(PLUGIN, view)
        .unwrap();
    assert!(plugins.has_focus());
    plugins
}

fn render_grid(ui: &PluginUi, plugins: &PluginHost, editor: &EditorState) -> CellGrid {
    let mut grid = CellGrid::new(80, 24);
    draw_layers(Some(ui), plugins, editor, &mut grid, &UiTheme::default());
    grid
}

fn ui_of(services: &RuntimeServices) -> &PluginUi {
    services.externals.as_ref().unwrap().plugin_ui()
}

/// The pending list opens from the chat too, so it must show over it.
#[test]
fn the_picker_draws_over_the_chat() {
    let mut ui = PluginUi::default();
    let mut editor = EditorState::new();
    let _ = editor.compute_tab_layout(80, 24);
    let tab = editor.new_tab();
    ui.chats.open(&mut editor, tab, "harness", None);
    let _ = editor.compute_tab_layout(80, 24);
    let plugins = host_with_picker(tab);
    let grid = render_grid(&ui, &plugins, &editor);
    let screen = screen_text(&grid);
    assert!(screen.contains("Which crate?"), "{screen}");
}

#[test]
fn all_plugin_windows_draw_over_map_tab_and_preserve_cursor() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join("marker_file.rs"), "fn main() {}\n").unwrap();
    let (ui, editor) = open_map_tab();
    let tab = editor.active_tab_id();

    // Baseline: without a focused plugin window, the map tab renders and hides the cursor.
    let baseline = render_grid(&ui, &PluginHost::new(), &editor);
    let baseline_screen = screen_text(&baseline);
    assert!(baseline_screen.contains("Step One"), "{baseline_screen}");
    assert!(baseline.cursor_pos().is_none());

    // Picker: renders over the map tab and keeps its input cursor visible.
    let picker_grid = render_grid(&ui, &host_with_picker(tab), &editor);
    let picker_screen = screen_text(&picker_grid);
    assert!(picker_screen.contains("Which crate?"), "{picker_screen}");
    assert!(
        picker_grid.cursor_pos().is_some(),
        "focused Picker cursor must survive rendering over a map tab"
    );

    // Packages, FileTree, and PluginViews all render above the map tab.
    for (name, host, expected) in [
        ("Packages", host_with_packages(tmp.path()), "Packages"),
        (
            "FileTree",
            host_with_file_tree(tmp.path()),
            "marker_file.rs",
        ),
        ("PluginViews", host_with_plugin_views(), "PluginViewMarker"),
    ] {
        let grid = render_grid(&ui, &host, &editor);
        let screen = screen_text(&grid);
        assert!(
            screen.contains(expected),
            "{name} should draw over map tab:\n{screen}"
        );
    }
}

#[test]
fn all_plugin_windows_draw_over_flow_step_card() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join("marker_file.rs"), "fn main() {}\n").unwrap();
    let (ui, editor) = open_step_flow();
    let tab = editor.active_tab_id();

    let baseline = screen_text(&render_grid(&ui, &PluginHost::new(), &editor));
    assert!(baseline.contains("Step One"), "{baseline}");

    let picker_grid = render_grid(&ui, &host_with_picker(tab), &editor);
    let picker_screen = screen_text(&picker_grid);
    assert!(picker_screen.contains("Which crate?"), "{picker_screen}");
    assert!(picker_grid.cursor_pos().is_some());

    for (name, host, expected) in [
        ("Packages", host_with_packages(tmp.path()), "Packages"),
        (
            "FileTree",
            host_with_file_tree(tmp.path()),
            "marker_file.rs",
        ),
        ("PluginViews", host_with_plugin_views(), "PluginViewMarker"),
    ] {
        let grid = render_grid(&ui, &host, &editor);
        let screen = screen_text(&grid);
        assert!(
            screen.contains(expected),
            "{name} should draw over flow step card:\n{screen}"
        );
    }
}

#[test]
fn dialog_draws_above_plugin_window_and_map_tab() {
    let (ui, mut editor) = open_map_tab();
    let tab = editor.active_tab_id();
    let plugins = host_with_picker(tab);
    editor.set_dialog(Some(DialogSnapshot::new(
        "Confirm Deploy",
        vec!["Proceed with release?".to_owned()],
        vec![
            DialogChoice::new("Yes", Some('y')),
            DialogChoice::new("No", Some('n')),
        ],
        1,
    )));
    let screen = screen_text(&render_grid(&ui, &plugins, &editor));
    assert!(screen.contains("Confirm Deploy"), "{screen}");
}

#[test]
fn plugin_ui_key_yields_to_focused_window_over_flow_step_card() {
    let mut editor = EditorState::new();
    let _ = editor.compute_tab_layout(80, 24);
    let tab = editor.active_tab_id();
    let mut modal = ModalEngine::new();
    let mut externals = Externals::empty_for_test();
    externals
        .plugin_ui_mut()
        .flows
        .handle_open(PLUGIN, sample_flow_params(FlowViewMode::Step))
        .unwrap();
    let mut services = RuntimeServices::bare(host_with_picker(tab));
    services.externals = Some(externals);

    for kp in [
        plain(KeyCode::Esc),
        ch('q'),
        ch('j'),
        ch('k'),
        ch('m'),
        ch('1'),
        ch('9'),
        ch('a'),
        ch('x'),
    ] {
        assert_eq!(
            key(kp, &mut editor, &mut modal, &mut services),
            None,
            "focused PluginHost window must receive {kp:?} instead of flow step card"
        );
    }

    // Flow stayed open on the first node without emitting actions.
    let flows = &ui_of(&services).flows;
    assert!(flows.has_open());
    assert_eq!(flows.active().unwrap().active_node, "n1");

    // Dispatching Esc to PluginHost closes only the Picker, not the flow.
    let _ = services
        .plugins
        .handle_key(plain(KeyCode::Esc), &editor, modal.registry(), (80, 24));
    assert!(!services.plugins.has_focus());
    assert!(ui_of(&services).flows.has_open());

    // Once unfocused, the flow handles navigation and dismiss keys again.
    assert_eq!(
        key(ch('j'), &mut editor, &mut modal, &mut services),
        Some(true)
    );
    assert_eq!(ui_of(&services).flows.active().unwrap().active_node, "n2");
    assert_eq!(
        key(plain(KeyCode::Esc), &mut editor, &mut modal, &mut services),
        Some(true)
    );
    assert!(!ui_of(&services).flows.has_open());
}

#[test]
fn plugin_ui_key_yields_to_focused_window_over_flow_inline_input() {
    let mut editor = EditorState::new();
    let _ = editor.compute_tab_layout(80, 24);
    let tab = editor.active_tab_id();
    let mut modal = ModalEngine::new();
    let mut externals = Externals::empty_for_test();
    externals
        .plugin_ui_mut()
        .flows
        .handle_open(PLUGIN, sample_flow_params(FlowViewMode::Step))
        .unwrap();
    let mut services = RuntimeServices::bare(PluginHost::new());
    services.externals = Some(externals);

    // Activate flow inline input while no plugin window has focus.
    assert_eq!(
        key(ch('i'), &mut editor, &mut modal, &mut services),
        Some(true)
    );
    assert!(ui_of(&services).flows.is_input_active());

    // Focus a Picker over the active inline input; all keys must bypass plugin_ui::key.
    services.plugins = host_with_picker(tab);
    for kp in [
        ch('x'),
        plain(KeyCode::Backspace),
        plain(KeyCode::Left),
        plain(KeyCode::Right),
        plain(KeyCode::Enter),
        plain(KeyCode::Esc),
    ] {
        assert_eq!(
            key(kp, &mut editor, &mut modal, &mut services),
            None,
            "focused PluginHost window must receive {kp:?} instead of flow inline input"
        );
    }
    let active = ui_of(&services).flows.active().unwrap();
    let input = active.input.as_ref().expect("inline input stays active");
    assert_eq!(input.buffer, "");

    // After dismissing the Picker, inline input receives keys again.
    let _ = services
        .plugins
        .handle_key(plain(KeyCode::Esc), &editor, modal.registry(), (80, 24));
    assert!(!services.plugins.has_focus());
    assert_eq!(
        key(ch('z'), &mut editor, &mut modal, &mut services),
        Some(true)
    );
    let input = ui_of(&services)
        .flows
        .active()
        .unwrap()
        .input
        .as_ref()
        .unwrap();
    assert_eq!(input.buffer, "z");
    assert_eq!(
        key(plain(KeyCode::Esc), &mut editor, &mut modal, &mut services),
        Some(true)
    );
    assert!(!ui_of(&services).flows.is_input_active());
}

#[test]
fn draw_layers_places_hardware_cursor_on_dialog_choice_over_focused_plugin() {
    let mut editor = EditorState::new();
    let _ = editor.compute_tab_layout(80, 24);
    editor.set_dialog(Some(ruvi_core::overlays::DialogSnapshot::new(
        "Confirm package",
        vec!["Plugin demo wants to install plugin:".into(), "toy".into()],
        vec![
            ruvi_core::overlays::DialogChoice::new("Deny", Some('n')),
            ruvi_core::overlays::DialogChoice::new("Allow", Some('y')),
        ],
        0,
    )));
    let mut plugins = PluginHost::new();
    plugins.register(picker::plugin_spec(
        std::env::temp_dir(),
        false,
        picker::Hooks::default(),
    ));
    assert!(plugins.load(picker::PLUGIN_NAME));
    plugins.get_mut::<Picker>().unwrap().open_pending(vec![]);
    assert!(plugins.has_focus());

    let mut grid = CellGrid::new(80, 24);
    draw_layers(None, &plugins, &editor, &mut grid, &UiTheme::default());
    let deny_row = (0..24)
        .find(|&r| grid.row_text(r).contains("❯ Deny"))
        .expect("Deny choice visible");
    let marker_col = u16::try_from(
        grid.row_text(deny_row)
            .chars()
            .position(|c| c == '❯')
            .unwrap(),
    )
    .unwrap();
    assert_eq!(grid.cursor_pos(), Some((deny_row, marker_col)));
    assert_eq!(grid.cursor_shape(), CursorShape::Block);
}
