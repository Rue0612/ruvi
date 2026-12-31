//! Tests of Ruvi's marks on the map of a review.

use std::path::{Path, PathBuf};

use ruvi_core::flow::FlowMark;
use ruvi_core::review::ReviewFile;
use ruvi_protocols::plugin::UiFlowOpenParams;
use serde_json::{Value, json};

use super::super::map_owners::HunkKey;
use super::*;

const ROOT: &str = "/nowhere";
const BEFORE: &str = "a\nb\nc\n";
const AFTER: &str = "A\nb\nC\n";

fn review(paths: &[&str]) -> ReviewSession {
    let file = |path: &&str| {
        let path = Path::new(ROOT).join(path);
        ReviewFile::from_texts(path, None, None, BEFORE, AFTER)
    };
    ReviewSession {
        id: 1,
        root: PathBuf::from(ROOT),
        files: paths.iter().map(file).collect(),
        ..ReviewSession::default()
    }
}

/// A node about `lines` of `file`, or about all of it.
fn node(id: &str, file: &str, line: Option<usize>) -> Value {
    let mut target = json!({ "kind": "review", "review": 1, "file": file });
    if let Some(line) = line {
        target["line"] = json!(line);
    }
    // What a plugin says about running changes nothing.
    let card = json!({ "lines": [[{ "text": "can run", "style": "risk" }]] });
    json!({ "id": id, "title": id, "body": "", "target": target, "card": card })
}

fn flow(nodes: &[Value]) -> FlowSession {
    let params = json!({ "nodes": nodes });
    let params: UiFlowOpenParams = serde_json::from_value(params).unwrap();
    let mut flows = PluginFlows::new();
    let id = flows.handle_open("agent", params).unwrap().0.flow.0;
    flows.session_mut(id).unwrap().clone()
}

fn mark(
    flow: &FlowSession,
    review: &ReviewSession,
    answered: &Answered,
    id: &str,
) -> Option<FlowMark> {
    let asking = Asking {
        flow,
        review,
        answered,
    };
    asking
        .marks(&waiting_files(review, &BuildFiles::default()))
        .get(id)
        .copied()
}

#[test]
fn only_a_change_that_waits_and_can_run_is_marked() {
    let flow = flow(&[
        node("script", "build.rs", None),
        node("code", "src/lib.rs", None),
    ]);
    let mut review = review(&["build.rs", "src/lib.rs"]);
    let none = Answered::new();
    let of = |review: &ReviewSession, id: &str| mark(&flow, review, &none, id);
    assert_eq!(of(&review, "script"), Some(FlowMark::CanRun));
    assert_eq!(of(&review, "code"), None, "whatever the plugin says");

    for file in &mut review.files {
        file.decide(0, HunkDecision::Accepted, None);
    }
    assert_eq!(of(&review, "script"), Some(FlowMark::CanRun), "half waits");
    assert_eq!(of(&review, "code"), None, "half waits");
    review.files[0].decide(0, HunkDecision::Rejected, None);
    assert_eq!(of(&review, "script"), Some(FlowMark::CanRun), "half waits");
    for file in &mut review.files {
        file.decide(1, HunkDecision::Accepted, None);
    }
    assert_eq!(of(&review, "script"), Some(FlowMark::Rejected));
    assert_eq!(of(&review, "code"), Some(FlowMark::Accepted));
}

/// Two nodes about one hunk: it is accepted when both said yes, but the one
/// that did has its answer.
#[test]
fn a_node_that_said_yes_is_accepted_while_another_still_waits() {
    let flow = flow(&[
        node("one", "src/lib.rs", Some(0)),
        node("other", "src/lib.rs", Some(0)),
    ]);
    let review = review(&["src/lib.rs"]);
    let key = HunkKey::of(0, &review.files[0], 0);
    let yes = Answered::from([("one".to_owned(), key)]);
    assert_eq!(mark(&flow, &review, &yes, "one"), Some(FlowMark::Accepted));
    assert_eq!(mark(&flow, &review, &yes, "other"), None);
}

/// Marks are made again after an edit or an answer, and only then.
#[test]
fn an_edit_or_an_answer_makes_the_marks_again() {
    let flow = flow(&[node("code", "src/lib.rs", None)]);
    let mut review = review(&["src/lib.rs"]);
    let none = Answered::new();
    let first = MarkedAt::new(&flow, &review, &none);
    assert_eq!(first, MarkedAt::new(&flow, &review, &none));
    review.files[0].set_after_text("Z\nb\nC\n");
    let edited = MarkedAt::new(&flow, &review, &none);
    assert_ne!(first, edited);
    review.files[0].decide(0, HunkDecision::Rejected, None);
    assert_ne!(edited, MarkedAt::new(&flow, &review, &none));
}
