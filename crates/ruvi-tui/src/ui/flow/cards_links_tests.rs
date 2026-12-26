//! The links between cards that are not the middle one.

use super::*;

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
