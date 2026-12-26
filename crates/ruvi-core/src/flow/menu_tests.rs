use super::*;
use crate::flow::{FlowNodeKind, FlowTarget};

fn node(actions: &[(&str, Option<char>)]) -> FlowNodeState {
    let action = |(id, key): &(&str, Option<char>)| FlowActionState {
        id: (*id).to_owned(),
        label: format!("do {id}"),
        key: *key,
        input: false,
        placeholder: None,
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
