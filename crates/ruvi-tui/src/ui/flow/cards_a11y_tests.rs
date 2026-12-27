use super::*;
use crate::ui::selection::SELECTION_GLYPH;

fn linearize(channel: u8) -> f64 {
    let s = f64::from(channel) / 255.0;
    if s <= 0.04045 {
        s / 12.92
    } else {
        ((s + 0.055) / 1.055).powf(2.4)
    }
}

fn relative_luminance(color: Color) -> f64 {
    let Color::Rgb(r, g, b) = color else {
        panic!("expected RGB color, got {color:?}");
    };
    0.2126 * linearize(r) + 0.7152 * linearize(g) + 0.0722 * linearize(b)
}

fn contrast_ratio(a: Color, b: Color) -> f64 {
    let l1 = relative_luminance(a);
    let l2 = relative_luminance(b);
    let (hi, lo) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
    (hi + 0.05) / (lo + 0.05)
}

#[test]
fn selected_bordered_and_borderless_cards_render_marker_and_bold_title() {
    let mut store = store(vec![project("wordcount"), agent("claude-1")], "wordcount");
    let theme = UiTheme::default();

    // Default selection is the bordered project card ("wordcount").
    let drawn = draw(&store, &MapView::default(), AREA, &keys());
    let text = drawn.text();
    assert!(text.contains("❯ wordcount"), "{text}");
    assert!(!text.contains("❯ AGENT claude-1"), "{text}");

    let marker = drawn.cell(SELECTION_GLYPH);
    assert_eq!(marker.fg, theme.dialog_key_fg);
    assert_eq!(marker.bg, theme.map.selected_bg);
    assert_eq!(marker.modifiers, CellModifiers::BOLD);

    let selected_title = drawn.cell("wordcount");
    assert_eq!(selected_title.fg, theme.fg);
    assert_eq!(selected_title.modifiers, CellModifiers::BOLD);

    let unselected_title = drawn.cell("claude-1");
    assert_eq!(unselected_title.fg, theme.fg);
    assert_eq!(unselected_title.modifiers, CellModifiers::NONE);

    // Switch selection to the borderless agent card ("claude-1").
    let flow_id = store.sessions()[0].id;
    assert!(store.activate_node(flow_id, "claude-1"));
    let drawn = draw(&store, &MapView::default(), AREA, &keys());
    let text = drawn.text();
    assert!(text.contains("❯ AGENT claude-1"), "{text}");
    assert!(text.contains("waiting"), "{text}");
    assert!(!text.contains("❯ wordcount"), "{text}");

    let marker = drawn.cell(SELECTION_GLYPH);
    assert_eq!(marker.fg, theme.dialog_key_fg);
    assert_eq!(marker.bg, theme.map.selected_bg);
    assert_eq!(marker.modifiers, CellModifiers::BOLD);

    let selected_title = drawn.cell("claude-1");
    assert_eq!(selected_title.fg, theme.fg);
    assert_eq!(selected_title.modifiers, CellModifiers::BOLD);

    let unselected_title = drawn.cell("wordcount");
    assert_eq!(unselected_title.fg, theme.fg);
    assert_eq!(unselected_title.modifiers, CellModifiers::NONE);
}

#[test]
fn plain_text_output_distinguishes_selection_under_no_color() {
    let mut store = store(vec![project("wordcount"), agent("claude-1")], "wordcount");
    let first_plain = draw(&store, &MapView::default(), AREA, &keys()).text();

    let flow_id = store.sessions()[0].id;
    assert!(store.activate_node(flow_id, "claude-1"));
    let second_plain = draw(&store, &MapView::default(), AREA, &keys()).text();

    assert_ne!(first_plain, second_plain);
    assert!(first_plain.contains("❯ wordcount"));
    assert!(!first_plain.contains("❯ AGENT claude-1"));
    assert!(second_plain.contains("❯ AGENT claude-1"));
    assert!(!second_plain.contains("❯ wordcount"));
}

#[test]
fn borderless_labels_and_selection_marker_meet_wcag_contrast() {
    let mut store = store(vec![project("wordcount"), agent("claude-1")], "wordcount");
    let theme = UiTheme::default();

    // Unselected borderless card label.
    let unselected = draw(&store, &MapView::default(), AREA, &keys());
    let label_unsel = unselected.cell("AGENT");
    assert_eq!(label_unsel.fg, theme.fg);
    assert_eq!(label_unsel.bg, theme.map.node_bg);
    let ratio_unsel = contrast_ratio(label_unsel.fg, label_unsel.bg);
    assert!(
        ratio_unsel >= 4.5,
        "unselected borderless label contrast was {ratio_unsel:.2}:1, expected >= 4.5:1"
    );

    // Selected borderless card label and selection marker.
    let flow_id = store.sessions()[0].id;
    assert!(store.activate_node(flow_id, "claude-1"));
    let selected = draw(&store, &MapView::default(), AREA, &keys());
    let label_sel = selected.cell("AGENT");
    assert_eq!(label_sel.fg, theme.fg);
    assert_eq!(label_sel.bg, theme.map.selected_bg);
    let ratio_sel = contrast_ratio(label_sel.fg, label_sel.bg);
    assert!(
        ratio_sel >= 4.5,
        "selected borderless label contrast was {ratio_sel:.2}:1, expected >= 4.5:1"
    );

    let marker_ratio = contrast_ratio(theme.dialog_key_fg, theme.map.selected_bg);
    assert!(
        marker_ratio >= 3.0,
        "selection marker contrast was {marker_ratio:.2}:1, expected >= 3.0:1"
    );
}

fn draw_with_theme(
    store: &FlowStore,
    view: &MapView,
    area: Rect,
    keys: &[(String, String)],
    theme: &UiTheme,
) -> Drawn {
    let session = &store.sessions()[0];
    let canvas = cards_canvas(area);
    let size = (usize::from(canvas.width), usize::from(canvas.height));
    let sizes = MapSizes {
        textwidth: 80,
        view: size,
        line_detour: 30,
    };
    let map = view.layout(session, sizes);
    let placement = view.placement(&map, size);
    let mut grid = CellGrid::new(area.width, area.row + area.height);
    let frame = CardsFrame {
        gliding: &[],
        title: &session.title,
        summary: &session.summary,
        keys,
    };
    render_cards(&map, placement, frame, area, &mut grid, theme);
    Drawn {
        grid,
        map,
        placement,
    }
}

fn progress_card(id: &str) -> FlowNodeState {
    let progress = FlowSpan {
        progress: Some(FlowProgress { done: 2, total: 5 }),
        ..FlowSpan::default()
    };
    let card = FlowCardState {
        label: "GOAL".to_owned(),
        style: FlowStyle::Info,
        lines: vec![
            vec![progress, span(" 2 of 5", FlowStyle::Muted)],
            Vec::new(),
        ],
        ..FlowCardState::default()
    };
    node(id, id, card)
}

#[test]
fn progress_bar_is_legible_under_no_color_and_meets_track_contrast() {
    let mut store = store(vec![project("hub"), progress_card("goal-1")], "hub");
    let themes = [
        ("catppuccin-mocha", UiTheme::default()),
        ("high-contrast", UiTheme::high_contrast_transparent()),
    ];

    for (name, theme) in themes {
        // Unselected borderless card (node_bg).
        let flow_id = store.sessions()[0].id;
        assert!(store.activate_node(flow_id, "hub"));
        let unsel = draw_with_theme(&store, &MapView::default(), AREA, &[], &theme);
        let plain = unsel.text();
        assert_ne!(PROGRESS_FILLED, PROGRESS_EMPTY);
        let bar_line = plain.lines().find(|l| l.contains("2 of 5")).unwrap();
        assert!(bar_line.contains(PROGRESS_FILLED), "{plain}");
        assert!(bar_line.contains(PROGRESS_EMPTY), "{plain}");

        let filled_cell = unsel.cell(PROGRESS_FILLED);
        assert_eq!(filled_cell.modifiers, CellModifiers::BOLD);
        let empty_unsel = unsel.cell(&format!("{PROGRESS_EMPTY} 2 of 5"));
        assert_eq!(empty_unsel.fg, theme.indent_scope_fg);
        assert_eq!(empty_unsel.bg, theme.map.node_bg);
        assert_eq!(empty_unsel.modifiers, CellModifiers::NONE);
        let ratio_unsel = contrast_ratio(empty_unsel.fg, empty_unsel.bg);
        assert!(
            ratio_unsel >= 3.0,
            "{name} unselected track contrast was {ratio_unsel:.2}:1, expected >= 3.0:1"
        );

        // Selected borderless card (selected_bg).
        assert!(store.activate_node(flow_id, "goal-1"));
        let sel = draw_with_theme(&store, &MapView::default(), AREA, &[], &theme);
        let empty_sel = sel.cell(&format!("{PROGRESS_EMPTY} 2 of 5"));
        assert_eq!(empty_sel.fg, theme.indent_scope_fg);
        assert_eq!(empty_sel.bg, theme.map.selected_bg);
        let ratio_sel = contrast_ratio(empty_sel.fg, empty_sel.bg);
        assert!(
            ratio_sel >= 3.0,
            "{name} selected track contrast was {ratio_sel:.2}:1, expected >= 3.0:1"
        );
    }
}

#[test]
fn default_and_muted_link_labels_meet_wcag_aa_text_contrast() {
    const CATPPUCCIN_BASE: Color = Color::Rgb(30, 30, 46);
    const HIGH_CONTRAST_BASE: Color = Color::Rgb(0, 0, 0);

    let cases = [
        ("default label", FlowStyle::Default, "depends on"),
        ("muted label", FlowStyle::Muted, "optional link"),
    ];
    let themes = [
        ("catppuccin-mocha", UiTheme::default(), CATPPUCCIN_BASE),
        (
            "high-contrast",
            UiTheme::high_contrast_transparent(),
            HIGH_CONTRAST_BASE,
        ),
    ];

    for (case_name, style, label) in cases {
        let edge = FlowEdgeState {
            from: "claude-1".to_owned(),
            to: "claude-5".to_owned(),
            label: Some(label.to_owned()),
            tags: Vec::new(),
            style,
        };
        let store = two_agents_and(Some(edge), FlowStyle::Default);
        for (theme_name, theme, base_bg) in &themes {
            let drawn = draw_with_theme(&store, &MapView::default(), AREA, &[], theme);
            let cell = drawn.cell(label);
            let expected_fg = match style {
                FlowStyle::Default => theme.fg,
                FlowStyle::Muted => theme.indent_scope_fg,
                _ => unreachable!(),
            };
            assert_eq!(cell.fg, expected_fg, "{theme_name} {case_name}");
            let bg = match cell.bg {
                Color::Reset => *base_bg,
                color => color,
            };
            let ratio = contrast_ratio(cell.fg, bg);
            assert!(
                ratio >= 4.5,
                "{theme_name} {case_name} contrast was {ratio:.2}:1, expected >= 4.5:1"
            );
        }
    }
}
