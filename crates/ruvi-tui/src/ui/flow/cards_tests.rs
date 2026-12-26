use super::*;
use crate::ui::grid::Cell;
use crate::ui::selection::SELECTION_GLYPH;
use ruvi_core::flow::map::{MapSizes, MapView};
use ruvi_core::flow::{
    FlowCardState, FlowEdgeState, FlowLayout, FlowNodeKind, FlowNodeState, FlowOpenSpec, FlowStore,
    FlowTarget,
};

const AREA: Rect = Rect {
    row: 1,
    col: 0,
    width: 100,
    height: 25,
};

fn span(text: &str, style: FlowStyle) -> FlowSpan {
    FlowSpan {
        text: text.to_owned(),
        style,
    }
}

fn node(id: &str, title: &str, card: FlowCardState) -> FlowNodeState {
    FlowNodeState {
        id: id.to_owned(),
        title: title.to_owned(),
        body: String::new(),
        kind: FlowNodeKind::Explain,
        target: FlowTarget::None,
        actions: Vec::new(),
        group: None,
        tags: Vec::new(),
        card: Some(card),
    }
}

fn project(id: &str) -> FlowNodeState {
    let card = FlowCardState {
        label: "PROJECT".to_owned(),
        border: FlowBorder::Double,
        style: FlowStyle::Info,
        lines: vec![vec![span("6 agents", FlowStyle::Muted)], Vec::new()],
        ..FlowCardState::default()
    };
    node(id, id, card)
}

fn agent(id: &str) -> FlowNodeState {
    let card = FlowCardState {
        label: "AGENT".to_owned(),
        style: FlowStyle::Warn,
        status: Some(span("waiting", FlowStyle::Warn)),
        lines: vec![
            vec![
                span("Task: ", FlowStyle::Muted),
                span("Do not count the empty words", FlowStyle::Default),
            ],
            vec![span("Needs you: review 1", FlowStyle::Warn)],
        ],
        ..FlowCardState::default()
    };
    node(id, id, card)
}

fn store(nodes: Vec<FlowNodeState>, hub: &str) -> FlowStore {
    let edges = nodes.iter().skip(1).filter(|n| n.id != "other");
    let edges = edges.map(|n| FlowEdgeState {
        from: hub.to_owned(),
        to: n.id.clone(),
        label: None,
        tags: Vec::new(),
        style: FlowStyle::Default,
    });
    let spec = FlowOpenSpec {
        title: Some("Map".to_owned()),
        edges: edges.collect(),
        nodes,
        layout: FlowLayout::Around,
        summary: vec![
            span("6 agents", FlowStyle::Default),
            span(" · ", FlowStyle::Muted),
            span("1 waiting for you", FlowStyle::Warn),
        ],
        ..FlowOpenSpec::default()
    };
    let mut store = FlowStore::new();
    store.open("harness", spec).unwrap();
    store
}

struct Drawn {
    grid: CellGrid,
    map: MapLayout,
    placement: MapPlacement,
}

impl Drawn {
    fn text(&self) -> String {
        let rows: Vec<_> = (0..self.grid.height())
            .map(|r| self.grid.row_text(r))
            .collect();
        rows.join("\n")
    }

    /// The first cell of `text`.
    fn cell(&self, text: &str) -> &Cell {
        let (row, line) = (0..self.grid.height())
            .map(|r| (r, self.grid.row_text(r)))
            .find(|(_, line)| line.contains(text))
            .unwrap_or_else(|| panic!("no {text:?} in\n{}", self.text()));
        let before = &line[..line.find(text).unwrap()];
        let col = u16::try_from(before.width()).unwrap();
        self.grid.get(row, col).unwrap()
    }

    /// The color of the first cell of `text`.
    fn color(&self, text: &str) -> Color {
        self.cell(text).fg
    }
}

fn draw(store: &FlowStore, view: &MapView, area: Rect, keys: &[(String, String)]) -> Drawn {
    let session = &store.sessions()[0];
    let canvas = cards_canvas(area);
    let size = (usize::from(canvas.width), usize::from(canvas.height));
    let sizes = MapSizes {
        textwidth: 80,
        view: size,
    };
    let map = view.layout(session, sizes);
    let placement = view.placement(&map, size);
    let mut grid = CellGrid::new(area.width, area.row + area.height);
    let frame = CardsFrame {
        title: &session.title,
        summary: &session.summary,
        keys,
    };
    render_cards(&map, placement, frame, area, &mut grid, &UiTheme::default());
    Drawn {
        grid,
        map,
        placement,
    }
}

fn keys() -> Vec<(String, String)> {
    let keys = [("hjkl", "move"), ("<CR>", "open"), ("q", "back")];
    keys.map(|(k, d)| (k.to_owned(), d.to_owned())).to_vec()
}

#[test]
fn each_kind_of_card_has_its_name_and_border_in_theme_colors() {
    let store = store(vec![project("wordcount"), agent("claude-1")], "wordcount");
    let drawn = draw(&store, &MapView::default(), AREA, &keys());
    let text = drawn.text();
    let theme = UiTheme::default();
    for part in [
        "6 agents · 1 waiting for you",
        "╔═ PROJECT ══",
        "AGENT claude-1       waiting",
        "Task: Do not count the empt…",
        "Needs you: review 1",
        "hjkl move   <CR> open   q back",
    ] {
        assert!(text.contains(part), "{part:?} in\n{text}");
    }
    assert_eq!(drawn.color("╔"), theme.plugin_fg(PluginRole::Info));
    assert_eq!(drawn.color(BAR), theme.plugin_fg(PluginRole::Warn));
    assert_eq!(drawn.color("wordcount"), theme.fg);
    assert_eq!(drawn.color("│"), theme.map.link_fg);
}

#[test]
fn links_leave_a_side_on_one_line() {
    let mut nodes = vec![project("hub")];
    nodes.extend((1..=8).map(|n| agent(&format!("claude-{n}"))));
    let drawn = draw(&store(nodes, "hub"), &MapView::default(), AREA, &[]);
    let text = drawn.text();
    // Right and left of the hub: the near card straight on, the corners by
    // one line up and down.
    for turn in ["┌", "└", "┐", "┘", "┼"] {
        assert!(text.contains(turn), "{turn} in\n{text}");
    }
}

#[test]
fn a_hubs_own_map_names_the_way_to_it() {
    let store = store(
        vec![project("ruvi"), agent("claude-1"), project("other")],
        "ruvi",
    );
    let view = MapView {
        level: Some("ruvi".to_owned()),
        ..MapView::default()
    };
    let drawn = draw(&store, &view, AREA, &[]);
    assert!(drawn.text().contains("Map › ruvi"), "{}", drawn.text());
    assert!(!drawn.text().contains("other"));
}

#[test]
fn a_click_finds_the_card_and_not_the_keys_below() {
    let store = store(vec![project("hub"), agent("claude-1")], "hub");
    let drawn = draw(&store, &MapView::default(), AREA, &keys());
    let hub = drawn.map.find("hub").unwrap();
    let canvas = cards_canvas(AREA);
    let size = (usize::from(canvas.width), usize::from(canvas.height));
    let (col, row) = drawn.placement.to_view((hub.x, hub.y), size).unwrap();
    let at = (
        canvas.col + u16::try_from(col).unwrap(),
        canvas.row + u16::try_from(row).unwrap(),
    );
    let hit = |at| hit_test_cards(&drawn.map, drawn.placement, AREA, at);
    assert_eq!(hit(at), Some("hub"));
    assert_eq!(hit((0, canvas.row)), None);
    assert_eq!(hit((at.0, AREA.row + AREA.height - 1)), None);
}

#[test]
fn any_size_draws_without_a_panic() {
    let store = store(vec![project("hub"), agent("claude-1")], "hub");
    for width in 0..40 {
        for height in 0..8 {
            let area = Rect {
                row: 0,
                col: 0,
                width,
                height,
            };
            if width > 0 && height > 0 {
                let _ = draw(&store, &MapView::default(), area, &keys());
            }
        }
    }
}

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
