use super::*;
use ruvi_core::flow::map::{MapSizes, MapView};
use ruvi_core::flow::{
    FlowCardState, FlowEdgeState, FlowLayout, FlowNodeKind, FlowNodeState, FlowOpenSpec, FlowPlace,
    FlowProgress, FlowStore, FlowTarget,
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
        ..FlowSpan::default()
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

    /// The color of the first cell of `text`.
    fn color(&self, text: &str) -> Color {
        let (row, line) = (0..self.grid.height())
            .map(|r| (r, self.grid.row_text(r)))
            .find(|(_, line)| line.contains(text))
            .unwrap_or_else(|| panic!("no {text:?} in\n{}", self.text()));
        let before = &line[..line.find(text).unwrap()];
        let col = u16::try_from(before.width()).unwrap();
        self.grid.get(row, col).unwrap().fg
    }

    /// The background of the first cell of `text`.
    fn bg(&self, text: &str) -> Color {
        let (row, line) = (0..self.grid.height())
            .map(|r| (r, self.grid.row_text(r)))
            .find(|(_, line)| line.contains(text))
            .unwrap_or_else(|| panic!("no {text:?} in\n{}", self.text()));
        let before = &line[..line.find(text).unwrap()];
        let col = u16::try_from(before.width()).unwrap();
        self.grid.get(row, col).unwrap().bg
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

fn two_agents_and(edge: Option<FlowEdgeState>, style: FlowStyle) -> FlowStore {
    let mut nodes = vec![project("hub")];
    nodes.extend((1..=8).map(|n| agent(&format!("claude-{n}"))));
    let mut store = store(nodes, "hub");
    let id = store.sessions()[0].id;
    let session = store.get_mut(id).unwrap();
    session.edges[4].style = style;
    session.edges.extend(edge);
    store
}

#[test]
fn a_link_with_a_style_is_heavy_and_whole_over_the_plain_ones() {
    let store = two_agents_and(None, FlowStyle::Accent);
    let drawn = draw(&store, &MapView::default(), AREA, &[]);
    let theme = UiTheme::default();
    for glyph in ["┏", "┃", "┛"] {
        assert_eq!(drawn.color(glyph), theme.plugin_fg(PluginRole::Accent));
    }
    assert_eq!(drawn.color("─┐"), theme.map.link_fg);
}

#[test]
fn a_link_between_two_cards_says_why() {
    let conflict = FlowEdgeState {
        from: "claude-1".to_owned(),
        to: "claude-5".to_owned(),
        label: Some("both change find()".to_owned()),
        tags: Vec::new(),
        style: FlowStyle::Risk,
    };
    let store = two_agents_and(Some(conflict), FlowStyle::Default);
    let drawn = draw(&store, &MapView::default(), AREA, &[]);
    let risk = UiTheme::default().plugin_fg(PluginRole::Error);
    assert_eq!(drawn.color("━━━━"), risk);
    assert_eq!(drawn.color("both change find()"), risk);
}

#[test]
fn a_muted_card_is_fainter_than_the_others() {
    let mut waiting = agent("claude-2");
    waiting.card.as_mut().unwrap().style = FlowStyle::Muted;
    let store = store(vec![project("hub"), agent("claude-1"), waiting], "hub");
    let drawn = draw(&store, &MapView::default(), AREA, &[]);
    let theme = UiTheme::default();
    assert_eq!(drawn.color("claude-1"), theme.fg);
    assert_eq!(drawn.color("claude-2"), theme.plugin_fg(PluginRole::Muted));
}

#[test]
fn the_whole_map_shows_as_shapes_behind_a_hubs_own() {
    let nodes = vec![project("ruvi"), agent("claude-1"), project("other")];
    let store = store(nodes, "ruvi");
    let faint = |view: &MapView| {
        let drawn = draw(&store, view, AREA, &[]);
        let theme = UiTheme::default();
        let known = [theme.bg, theme.map.node_bg, theme.map.selected_bg];
        let cells = (0..AREA.height).flat_map(|r| (0..AREA.width).map(move |c| (r, c)));
        cells
            .filter(|&(r, c)| !known.contains(&drawn.grid.get(r + AREA.row, c).unwrap().bg))
            .count()
    };
    assert_eq!(faint(&MapView::default()), 0);
    let inside = MapView {
        level: Some("ruvi".to_owned()),
        ..MapView::default()
    };
    assert!(faint(&inside) > 0);
}

/// `node` in `place` of the outer map.
fn placed(mut node: FlowNodeState, (column, row): (i16, i16)) -> FlowNodeState {
    node.card.as_mut().unwrap().place = Some(FlowPlace { column, row });
    node
}

#[test]
fn a_link_to_a_far_card_turns_beside_it_and_not_behind_the_others() {
    let nodes = vec![
        placed(project("hub"), (0, 0)),
        placed(agent("near"), (1, 1)),
        placed(agent("far"), (2, 1)),
    ];
    let store = store(nodes, "hub");
    let area = Rect { width: 200, ..AREA };
    let drawn = draw(&store, &MapView::default(), area, &[]);
    let far = drawn.map.find("far").unwrap();
    let near = drawn.map.find("near").unwrap();
    let canvas = cards_canvas(area);
    let at = |x| {
        let row = far.middle_row();
        let (col, row) = drawn.placement.to_view((x, row), (200, 23)).unwrap();
        let line = drawn
            .grid
            .row_text(canvas.row + u16::try_from(row).unwrap());
        line.chars().nth(col).unwrap()
    };
    let gap: String = (near.x + near.width..far.x).map(at).collect();
    assert_eq!(gap, "  └─", "{}", drawn.text());
}

#[test]
fn a_long_title_goes_on_in_the_empty_lines_under_it() {
    let team = |lines: Vec<Vec<FlowSpan>>| {
        let card = FlowCardState {
            border: FlowBorder::Rounded,
            lines,
            ..FlowCardState::default()
        };
        let title = "The team that looks after the language server";
        let store = store(vec![node("team", title, card)], "team");
        draw(&store, &MapView::default(), AREA, &[]).text()
    };
    let agents = || vec![span("4 agents", FlowStyle::Muted)];
    let free = team(vec![Vec::new(), agents()]);
    assert!(free.contains("language server"), "{free}");
    assert!(!free.contains('…'), "{free}");
    let full = team(vec![agents(), Vec::new()]);
    assert!(full.contains('…'), "{full}");
}

#[test]
fn a_bar_fills_the_room_its_text_leaves() {
    let progress = |done| FlowSpan {
        progress: Some(FlowProgress { done, total: 5 }),
        ..FlowSpan::default()
    };
    let tokens = FlowSpan {
        right: true,
        ..span("31k", FlowStyle::Muted)
    };
    let card = FlowCardState {
        border: FlowBorder::Square,
        lines: vec![
            vec![progress(2), span(" 2 of 5", FlowStyle::Muted)],
            vec![span("Now", FlowStyle::Muted), tokens],
        ],
        ..FlowCardState::default()
    };
    let store = store(vec![node("goal", "Faster code", card)], "goal");
    let drawn = draw(&store, &MapView::default(), AREA, &[]);
    let text = drawn.text();
    let line = |part: &str| text.lines().find(|l| l.contains(part)).unwrap().trim();
    assert!(line("2 of 5").starts_with("│ ━━━━━━"), "{text}");
    assert!(line("2 of 5").contains("━ 2 of 5 │"), "{text}");
    assert!(line("Now").ends_with(" 31k │"), "{text}");
    let theme = UiTheme::default();
    assert_eq!(drawn.color("━"), style_color(FlowStyle::Ok, &theme));
    assert_eq!(drawn.color("━ 2 of 5"), theme.map.link_fg);
}

#[test]
fn the_status_of_a_bordered_card_is_on_its_border() {
    let card = FlowCardState {
        label: "GOAL".to_owned(),
        border: FlowBorder::Square,
        status: Some(span("new", FlowStyle::Ok)),
        ..FlowCardState::default()
    };
    let store = store(vec![node("goal", "Show types", card)], "goal");
    let text = draw(&store, &MapView::default(), AREA, &[]).text();
    let row = |part: &str| text.lines().find(|l| l.contains(part)).unwrap().trim();
    assert!(row("GOAL").starts_with("┌─ GOAL ─"), "{text}");
    assert!(row("GOAL").ends_with("─ new ─┐"), "{text}");
    assert!(!row("Show types").contains("new"), "{text}");
}

fn team(id: &str) -> FlowNodeState {
    let card = FlowCardState {
        label: "TEAM".to_owned(),
        border: FlowBorder::Folder,
        status: Some(span("2 agents", FlowStyle::Muted)),
        lines: vec![vec![span("1 goal", FlowStyle::Muted)], Vec::new()],
        ..FlowCardState::default()
    };
    node(id, id, card)
}

#[test]
fn a_folder_is_a_tab_over_a_tinted_body_in_theme_colors() {
    let store = store(vec![project("hub"), team("Interface")], "hub");
    let drawn = draw(&store, &MapView::default(), AREA, &[]);
    let theme = UiTheme::default();
    let b = drawn
        .map
        .boxes
        .iter()
        .find(|b| b.id == "Interface")
        .unwrap();
    assert_eq!(b.height, 4, "tab, name and two lines");

    let text = drawn.text();
    let top = text.lines().find(|l| l.contains("TEAM")).unwrap();
    let folder = &top[top.find("TEAM").unwrap()..];
    assert!(folder.starts_with("TEAM   ▙▁▁"), "{top:?}");
    let body: Vec<_> = text.lines().filter(|l| l.contains("Interface")).collect();
    assert!(body[0].contains("2 agents"), "{text}");
    assert!(!body[0].contains("TEAM"), "{text}");
    assert!(!text.contains(BAR), "{text}");
    assert_eq!(drawn.color("▙"), theme.map.group_fg);

    let tint = folder_tint(theme.map.group_fg, &theme);
    assert_eq!(drawn.bg("Interface"), tint);
    assert_eq!(drawn.bg("TEAM"), theme.map.group_fg);
}

#[test]
fn a_folder_with_the_cursor_has_the_selected_background() {
    let store = store(vec![team("Interface")], "Interface");
    let drawn = draw(&store, &MapView::default(), AREA, &[]);
    assert_eq!(drawn.bg("Interface"), UiTheme::default().map.selected_bg);
}

/// A goal card at `(column, row)` of the map.
fn at(id: &str, border: FlowBorder, (column, row): (i16, i16)) -> FlowNodeState {
    let card = FlowCardState {
        label: "GOAL".to_owned(),
        border,
        style: FlowStyle::Accent,
        place: Some(FlowPlace { column, row }),
        ..FlowCardState::default()
    };
    node(id, id, card)
}

/// The corners of the links of a goal at the top left and a team at the
/// bottom right, with `between` them.
fn corners(between: &[FlowNodeState]) -> (Vec<String>, String) {
    let mut nodes = vec![at("goal", FlowBorder::Square, (0, 0))];
    nodes.push(at("team", FlowBorder::Folder, (1, 1)));
    nodes.extend_from_slice(between);
    let drawn = draw(&store(nodes, "goal"), &MapView::default(), AREA, &[]);
    let link = UiTheme::default().map.link_fg;
    let grid = &drawn.grid;
    let corners = (0..grid.height())
        .flat_map(|row| {
            (0..grid.width()).filter_map(move |col| {
                let symbol = grid.row_text(row).chars().nth(usize::from(col))?;
                let corner = "└┐┌┘".contains(symbol) && grid.get(row, col)?.fg == link;
                corner.then(|| symbol.to_string())
            })
        })
        .collect();
    (corners, drawn.text())
}

#[test]
fn a_diagonal_link_has_one_corner_and_joins_the_border_it_leaves() {
    let (corners, text) = corners(&[]);
    assert_eq!(corners, ["└"], "{text}");
    assert!(text.contains('┬'), "out of the bottom: {text}");
}

#[test]
fn a_card_in_the_way_keeps_the_two_corner_path() {
    let (corners, text) = corners(&[at("between", FlowBorder::Square, (0, 1))]);
    assert!(corners.len() > 1, "{corners:?}: {text}");
}
