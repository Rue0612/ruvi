//! The links between cards that are not the middle one.

use super::*;
use ruvi_core::flow::map::MapStep;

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

#[test]
fn cards_side_by_side_are_linked_by_a_straight_line_whatever_their_heights() {
    let short = at("goal", FlowBorder::Square, (0, 0));
    let mut tall = at("team", FlowBorder::Square, (1, 0));
    if let Some(card) = &mut tall.card {
        card.lines = vec![Vec::new(); 4];
    }
    let drawn = draw(
        &store(vec![short, tall], "goal"),
        &MapView::default(),
        AREA,
        &[],
    );
    assert!(drawn.text().contains("┝") || drawn.text().contains("├"));
    let link = UiTheme::default().map.link_fg;
    let corners = drawn.text().lines().enumerate().any(|(row, line)| {
        line.chars().enumerate().any(|(col, c)| {
            let cell = drawn
                .grid
                .get(u16::try_from(row).unwrap(), u16::try_from(col).unwrap());
            "└┐┌┘".contains(c) && cell.is_some_and(|cell| cell.fg == link)
        })
    });
    assert!(!corners, "{}", drawn.text());
}

/// The colors of the thin line between a hub and a card under it, in a map
/// that also has a line between two other cards, so that lines are kept.
fn thin_line(style: FlowStyle, theme: &UiTheme) -> Color {
    let nodes = vec![
        at("hub", FlowBorder::Double, (0, 0)),
        at("under", FlowBorder::Square, (0, 1)),
        at("goal", FlowBorder::Square, (1, -1)),
        at("team", FlowBorder::Folder, (1, 0)),
    ];
    let mut session = store(nodes, "hub").sessions()[0].clone();
    let edge = |from: &str, to: &str, style| FlowEdgeState {
        from: from.to_owned(),
        to: to.to_owned(),
        label: None,
        tags: Vec::new(),
        style,
    };
    session.edges = vec![
        edge("hub", "under", style),
        edge("goal", "team", FlowStyle::Accent),
    ];
    let size = (usize::from(AREA.width), usize::from(AREA.height) - 2);
    let sizes = MapSizes {
        textwidth: 80,
        view: size,
        line_detour: 30,
    };
    let view = MapView::default();
    let map = view.layout(&session, sizes);
    let mut grid = CellGrid::new(AREA.width, AREA.row + AREA.height);
    let frame = CardsFrame {
        views: None,
        waiting: None,
        moving: None,
        gliding: &[],
        title: "Map",
        summary: &[],
        keys: &[],
    };
    let placement = view.placement(&map, size);
    render_cards(&map, placement, frame, AREA, &mut grid, theme);
    // The first cell of the line, under the joint in the hub's border.
    let under = (0..grid.height()).find_map(|row| {
        let col = grid.row_text(row).chars().position(|c| c == '╤')?;
        grid.get(row + 1, u16::try_from(col).ok()?)
    });
    under.unwrap_or_else(|| panic!("no line")).fg
}

#[test]
fn kept_lines_follow_a_new_style_or_theme() {
    let theme = UiTheme::default();
    let mut other = theme.clone();
    other.map.link_fg = Color::Rgb(1, 2, 3);
    assert_eq!(thin_line(FlowStyle::Default, &theme), theme.map.link_fg);
    assert_eq!(thin_line(FlowStyle::Default, &other), other.map.link_fg);
    let warn = theme.plugin_fg(PluginRole::Warn);
    assert_eq!(thin_line(FlowStyle::Warn, &theme), warn);
    assert_eq!(thin_line(FlowStyle::Default, &theme), theme.map.link_fg);
}

#[test]
fn a_shape_of_the_map_behind_never_sticks_out_from_under_a_card() {
    let outer = |id: &str, place| {
        let mut team = at(id, FlowBorder::Folder, place);
        let card = team.card.as_mut().unwrap();
        card.lines = vec![Vec::new(); 3];
        card.opens = (id == "team").then(|| "inside".to_owned());
        team
    };
    let inner = |id: &str, place| {
        let mut task = at(id, FlowBorder::None, place);
        task.card.as_mut().unwrap().map = Some("inside".to_owned());
        task
    };
    let nodes = vec![
        outer("team", (0, 0)),
        outer("next", (1, 0)),
        inner("hub", (0, 0)),
        inner("task", (1, 0)),
    ];
    let inside = MapView {
        level: Some("inside".to_owned()),
        came: vec![MapStep {
            map: None,
            card: "team".to_owned(),
        }],
        ..MapView::default()
    };
    let drawn = draw(&store(nodes, "team"), &inside, AREA, &[]);
    assert_ne!(drawn.map.behind, []);
    let shade = crate::ui::flow::card_links::faint(
        &UiTheme::default(),
        crate::ui::flow::card_links::SHADOW_STRENGTH,
    );
    let cells = (0..AREA.height).flat_map(|r| (0..AREA.width).map(move |c| (r + AREA.row, c)));
    let shaded = cells.filter(|&(r, c)| drawn.grid.get(r, c).unwrap().bg == shade);
    assert_eq!(shaded.count(), 0, "{}", drawn.text());
}
