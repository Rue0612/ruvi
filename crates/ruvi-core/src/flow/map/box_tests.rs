//! Tests of a tree map's boxes: their second line, the one that grows, and
//! how the view and the keys follow it.

use super::*;

/// A review's map opens with a second line on each box: what the plugin says
/// changed, and how much a group holds. The selected one adds its
/// explanation after an empty line, and rows part the boxes.
#[test]
fn boxes_say_what_changed_on_a_second_line() {
    let mut session = walkthrough();
    session.nodes[2].card = Some(FlowCardState {
        lines: vec![vec![FlowSpan {
            text: "~ changed".to_owned(),
            ..FlowSpan::default()
        }]],
        ..FlowCardState::default()
    });
    let mut view = MapView::opening(&session);
    let _ = view.select(&mut session, "count_words");
    let map = view.layout(&session, SIZES);
    let note = |id: &str| map.find(id).unwrap().note.first().map(|s| s.text.clone());
    assert_eq!(note("count_words").as_deref(), Some("~ changed"));
    assert_eq!(note(&group_id("Core")).as_deref(), Some("2 items"));
    assert_eq!(note(&group_id("Data")).as_deref(), Some("1 item"));
    assert_eq!(note("is_blank"), None);
    let grown = map.find("count_words").unwrap();
    assert_eq!(grown.body, ["", "Stops at the limit."]);
    assert_eq!(grown.height, 4);
    assert!(map.find("is_blank").unwrap().y > grown.y + grown.height);

    view.whole(&mut session, SIZES, BIG_VIEW);
    let titles = view.layout(&session, SIZES);
    assert!(titles.boxes.iter().all(|b| b.height == 1), "titles only");
}

/// The plugin's line breaks stay, so that its facts can be one per line.
#[test]
fn an_explanation_keeps_its_line_breaks() {
    let text = "One two three.\n\n\nFour.\nFive.\n";
    assert_eq!(
        wrap_text(text, 9),
        ["One two", "three.", "", "Four.", "Five."]
    );
    assert_eq!(wrap_text(" \n", 9), Vec::<String>::new());
}

/// Moving sideways changes the column, however wide the selected box grew.
#[test]
fn moving_sideways_leaves_the_column() {
    let mut session = walkthrough();
    session.edges.clear();
    session.nodes[4].body = "word ".repeat(30);
    let mut view = MapView::opening(&session);
    let _ = view.select(&mut session, "answer");
    assert!(view.select_toward(&mut session, SIZES, MapDirection::Left));
    assert_eq!(view.selected.as_deref(), Some("summary"));
    let _ = view.select(&mut session, &group_id("Core"));
    assert!(view.select_toward(&mut session, SIZES, MapDirection::Right));
    let member = view.selected.as_deref().unwrap();
    assert!(["count_words", "is_blank"].contains(&member), "{member}");
}

/// The growing box leaves the other columns in the view, down to a width
/// that still reads well.
#[test]
fn a_growing_box_leaves_room_for_the_other_columns() {
    let mut session = walkthrough();
    session.nodes[0].body = "word ".repeat(60);
    let view = MapView::opening(&session);
    let sizes = |cols| MapSizes {
        textwidth: 80,
        view: (cols, 30),
        line_detour: 30,
    };
    assert!(view.layout(&session, sizes(100)).width <= 100);
    let narrow = view.layout(&session, sizes(40));
    let widest = narrow.selected().unwrap().body.iter();
    assert_eq!(widest.map(|l| text_width(l)).max(), Some(29), "6 words");
}

/// Until the user moves it, a map larger than the view shows the part around
/// the selected box, also when nodes come later.
#[test]
fn a_large_map_opens_around_the_selected_box() {
    let mut session = walkthrough();
    let view = MapView::opening(&session);
    let size = (30, 6);
    for more in 0..20 {
        let map = view.layout(&session, SIZES);
        let root = map.selected().unwrap();
        let at = view.placement(&map, size);
        let shown = at.to_view((root.x, root.middle_row()), size);
        assert!(shown.is_some(), "{more} nodes later");
        session
            .nodes
            .push(node(&format!("late{more}"), Some("Late"), ""));
    }
}
