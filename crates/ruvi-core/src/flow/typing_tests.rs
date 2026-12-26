use super::*;
use crate::flow::{FlowActionState, FlowNodeKind, FlowTarget};

fn typing(action: &str) -> Option<CardTyping> {
    let action_of = |id: &str, input| FlowActionState {
        id: id.to_owned(),
        label: format!("do {id}"),
        key: None,
        input,
        placeholder: None,
        section: (id == "say").then(|| "The goal".to_owned()),
    };
    let node = FlowNodeState {
        id: "a".to_owned(),
        title: "claude-6".to_owned(),
        body: String::new(),
        kind: FlowNodeKind::Explain,
        target: FlowTarget::None,
        actions: vec![
            action_of("limit", true),
            action_of("stop", false),
            action_of("say", true),
        ],
        group: None,
        tags: Vec::new(),
        card: None,
    };
    CardTyping::new(&node, action)
}

#[test]
fn only_an_action_that_asks_for_text_has_a_box() {
    assert_eq!(typing("limit").unwrap().label, "do limit");
    assert_eq!(typing("stop"), None);
    assert_eq!(typing("gone"), None);
}

#[test]
fn it_names_who_gets_the_text() {
    assert_eq!(typing("limit").unwrap().title, "claude-6");
    assert_eq!(typing("say").unwrap().title, "The goal");
}

#[test]
fn what_is_pasted_stays_one_line_and_within_the_limit() {
    let mut typing = typing("limit").unwrap();
    assert_eq!(typing.text(), None);
    typing.insert("one\r\ntwo\n");
    assert_eq!(typing.text(), Some("one two"));
    typing.insert(" ");
    assert_eq!(typing.text(), Some("one two "));
    typing.insert(&"x".repeat(2 * MAX_INPUT_CHARS));
    assert_eq!(typing.input.text().chars().count(), MAX_INPUT_CHARS);
}
