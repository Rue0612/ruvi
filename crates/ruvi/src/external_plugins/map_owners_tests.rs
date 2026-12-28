//! Tests of which changes each node of a review's map asks about.

use std::path::PathBuf;

use ruvi_core::flow::HOST_NODE_PREFIX;
use ruvi_protocols::plugin::UiFlowOpenParams;
use serde_json::{Value, json};

use super::super::flow::PluginFlows;
use super::*;

/// Two changed lines apart, then two new functions in one hunk.
const BEFORE: &str = "a\nb\nc\nd\ne\n";
const AFTER: &str = "A\nb\nC\nd\ne\nf1\nf2\n\ng1\ng2\n";

fn review() -> ReviewSession {
    let path = PathBuf::from("/work/src/lib.rs");
    ReviewSession {
        id: 1,
        root: PathBuf::from("/work"),
        files: vec![ReviewFile::from_texts(path, None, None, BEFORE, AFTER)],
        ..ReviewSession::default()
    }
}

fn flow(nodes: &Value) -> FlowSession {
    let params = json!({ "nodes": nodes });
    let params: UiFlowOpenParams = serde_json::from_value(params).unwrap();
    let mut flows = PluginFlows::new();
    let id = flows.handle_open("agent", params).unwrap().0.flow.0;
    flows.session_mut(id).unwrap().clone()
}

fn node(id: &str, target: &Value) -> Value {
    let mut full = json!({ "kind": "review", "review": 1, "file": "src/lib.rs" });
    for (key, value) in target.as_object().unwrap() {
        full[key] = value.clone();
    }
    json!({ "id": id, "title": id, "body": "", "target": full })
}

fn asked(flow: &FlowSession, answered: &Answered, id: &str) -> Vec<(usize, bool)> {
    let review = review();
    let asking = Asking {
        flow,
        review: &review,
        answered,
    };
    let (_, asked) = asking.asked(id).unwrap();
    asked.iter().map(|a| (a.hunk, a.lines.is_some())).collect()
}

/// Nodes of one hunk ask about their own lines, and the last of them about
/// the whole hunk, so the lines between them are asked about too.
#[test]
fn the_last_node_of_a_hunk_asks_about_all_of_it() {
    let flow = flow(&json!([
        node("f", &json!({ "line": 5, "endLine": 6 })),
        node("g", &json!({ "line": 8, "endLine": 9 })),
    ]));
    let none = Answered::new();
    assert_eq!(asked(&flow, &none, "f"), [(2, true)]);
    let key = HunkKey::of(0, &review().files[0], 2);
    let yes = Answered::from([("f".to_owned(), key)]);
    assert_eq!(asked(&flow, &yes, "g"), [(2, false)]);
}

/// A node of the whole file asks about what no line of another node does,
/// and what nobody asks about gets a node of Ruvi's own.
#[test]
fn what_no_node_explains_gets_one_of_ruvis_own() {
    let lines = node("a", &json!({ "line": 0 }));
    let alone = flow(&json!([lines]));
    let rest = rest_nodes(&alone, &review());
    assert_eq!(rest.len(), 1);
    assert_eq!(rest[0].title, "src/lib.rs");
    let line = &rest[0].card.as_ref().unwrap().lines[0];
    assert_eq!(line[0].text, "2 changes");
    let mut with_rest = alone;
    assert!(with_rest.set_host_nodes(rest));
    let host = format!("{HOST_NODE_PREFIX}0");
    assert_eq!(
        asked(&with_rest, &Answered::new(), &host),
        [(1, false), (2, false)]
    );

    let whole = flow(&json!([lines, node("file", &json!({}))]));
    assert_eq!(
        asked(&whole, &Answered::new(), "file"),
        [(1, false), (2, false)]
    );
    assert_eq!(rest_nodes(&whole, &review()), Vec::new());
}

/// A yes was to the text that was shown: once it changes, nobody said it.
#[test]
fn a_changed_hunk_is_another_one() {
    let mut review = review();
    let before = HunkKey::of(0, &review.files[0], 0);
    review.files[0].set_after_text(&AFTER.replacen('A', "evil", 1));
    assert_ne!(before, HunkKey::of(0, &review.files[0], 0));
}

/// Lines without a file, with a hunk, or out of order are refused, and so
/// is a node that takes the name of one of Ruvi's.
#[test]
fn bad_lines_and_reserved_ids_are_refused() {
    let refused = |node: Value| {
        let params = json!({ "nodes": [node] });
        let params: UiFlowOpenParams = serde_json::from_value(params).unwrap();
        PluginFlows::new().handle_open("agent", params).is_err()
    };
    assert!(refused(node("a", &json!({ "file": null, "line": 1 }))));
    assert!(refused(node("a", &json!({ "hunk": 0, "line": 1 }))));
    assert!(refused(node("a", &json!({ "line": 2, "endLine": 1 }))));
    assert!(refused(node("a", &json!({ "endLine": 1 }))));
    assert!(refused(node("ruvi:0", &json!({}))));
    assert!(!refused(node("a", &json!({ "line": 1, "side": "old" }))));
}
