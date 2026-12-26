use super::*;
use crate::flow::{FlowNodeKind, FlowProgress, FlowTarget};

fn node(actions: &[(&str, Option<char>)]) -> FlowNodeState {
    let action = |(id, key): &(&str, Option<char>)| FlowActionState {
        id: (*id).to_owned(),
        label: format!("do {id}"),
        key: *key,
        input: false,
        placeholder: None,
        section: None,
    };
    FlowNodeState {
        id: "a".to_owned(),
        title: "claude-6".to_owned(),
        body: String::new(),
        kind: FlowNodeKind::Explain,
        target: FlowTarget::None,
        actions: actions.iter().map(action).collect(),
        group: None,
        tags: Vec::new(),
        card: None,
    }
}

#[test]
fn a_card_with_no_actions_has_no_menu() {
    assert_eq!(CardMenu::new(&node(&[]), |_| true), None);
}

#[test]
fn a_key_it_may_not_have_is_neither_shown_nor_run() {
    let node = node(&[("open", None), ("stop", Some('x')), ("steal", Some('j'))]);
    let menu = CardMenu::new(&node, |key| key != 'j').unwrap();
    let keys: Vec<_> = menu.rows.iter().map(|row| row.key).collect();
    assert_eq!(keys, [None, Some('x'), None]);
    assert_eq!((menu.row_of('x'), menu.row_of('j')), (Some(1), None));
}

#[test]
fn the_selection_wraps_around() {
    let mut menu = CardMenu::new(&node(&[("a", None), ("b", None)]), |_| true).unwrap();
    menu.step(false);
    assert_eq!(menu.selected, 1);
    menu.step(true);
    assert_eq!(menu.selected, 0);
}

#[test]
fn a_heading_comes_once_over_the_actions_that_share_it() {
    let mut node = node(&[("open", None), ("say", None), ("stop", None)]);
    for action in &mut node.actions[1..] {
        action.section = Some("The goal".to_owned());
    }
    let menu = CardMenu::new(&node, |_| true).unwrap();
    let heading = CardMenuLine::Heading("The goal");
    let row = CardMenuLine::Row;
    let lines = [row(0), CardMenuLine::Empty, heading, row(1), row(2)];
    assert_eq!(menu.lines(), lines);
}

#[test]
fn a_bar_is_full_only_when_all_is_done() {
    let filled = |done, total| FlowProgress { done, total }.filled(10);
    let cases = [(0, 5), (1, 500), (2, 5), (499, 500), (5, 5), (9, 5), (0, 0)];
    assert_eq!(cases.map(|(d, t)| filled(d, t)), [0, 1, 4, 9, 10, 10, 0]);
}
