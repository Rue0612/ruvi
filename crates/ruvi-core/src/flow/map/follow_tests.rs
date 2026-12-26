use super::super::placed::tests::{SIZES, session, teams};
use super::*;

/// The map and the card a view is on after the plugin asked for `card`.
fn asked(view: &mut MapView, session: &mut FlowSession, card: &str) -> (Option<String>, String) {
    session.asked = Some(card.to_owned());
    assert!(view.follow(session, SIZES, SIZES.view));
    let map = view.layout(session, SIZES);
    (view.level.clone(), map.selected().unwrap().id.clone())
}

#[test]
fn the_card_asked_for_wins_over_the_one_selected() {
    let mut store = teams();
    let session = session(&mut store);
    let mut view = MapView::default();
    let _ = view.select(session, "a");
    assert_eq!(asked(&mut view, session, "b"), (None, "b".to_owned()));
    assert!(!view.follow(session, SIZES, SIZES.view), "only once");
}

#[test]
fn a_card_of_an_inner_map_opens_it_with_the_way_back() {
    let mut store = teams();
    let session = session(&mut store);
    let mut view = MapView::default();
    let there = (Some("goal".to_owned()), "goal.agent".to_owned());
    assert_eq!(asked(&mut view, session, "goal.agent"), there);
    let cards: Vec<_> = view.came.iter().map(|step| step.card.as_str()).collect();
    assert_eq!(cards, ["a", "a.goal"]);
    assert!(view.leave_placed(session));
    assert_eq!(view.selected.as_deref(), Some("a.goal"));
    assert_eq!(asked(&mut view, session, "project").0, None);
    assert_eq!(view.came, []);
}

#[test]
fn a_card_that_is_gone_changes_nothing() {
    let mut store = teams();
    let session = session(&mut store);
    let mut view = MapView::default();
    let _ = view.select(session, "a");
    session.asked = Some("gone".to_owned());
    assert!(!view.follow(session, SIZES, SIZES.view));
    assert_eq!(view.selected.as_deref(), Some("a"));
}
