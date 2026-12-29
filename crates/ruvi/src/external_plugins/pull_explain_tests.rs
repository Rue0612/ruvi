//! Tests of reading the explanations in the text of a pull request. A
//! stranger writes them.

use serde_json::{Value, json};

use super::*;

/// The text of a pull request with `block` in it, as an agent writes it.
pub(in crate::external_plugins) fn body(block: &Value) -> String {
    format!("What it does.\n\n<details>\n\n```ruvi-review\n{block:#}\n```\n\n</details>\n")
}

fn step(id: &str, next: &Value) -> Value {
    json!({"id": id, "title": id, "text": "why", "code": [{"path": "a.rs", "lines": [1, 2]}], "next": next})
}

fn read(block: &Value) -> Result<Explanations, String> {
    explanations(&body(block)).unwrap()
}

fn why_not(block: &Value) -> String {
    read(block).unwrap_err()
}

#[test]
fn reads_steps_along_their_paths() {
    let next = json!([{"to": "b", "how": "calls", "name": "go"}, {"to": "c", "if": "off"}]);
    let block = json!({
        "version": 1, "commit": "abc",
        "paths": [{"start": "You press x", "steps": ["a", "c", "b"]}],
        "tests": ["t"],
        "steps": [step("a", &next), step("b", &json!([])), step("c", &json!([])), step("t", &json!([]))],
    });
    let said = read(&block).unwrap();
    assert_eq!(written_for(&body(&block)).as_deref(), Some("abc"));
    assert_eq!(explained_steps(&body(&block)), Some(4));
    let paths = said
        .paths
        .iter()
        .map(|p| (&*p.title, p.has_order, &*p.steps));
    let expected: [(&str, bool, &[usize]); 2] =
        [("You press x", true, &[0, 2, 1]), (TESTS, false, &[3])];
    assert_eq!(paths.collect::<Vec<_>>(), expected);
    let first = &said.steps[0];
    // From 1 on GitHub, from 0 here.
    assert_eq!(first.places[0].lines, Some((DiffSide::Proposed, 0, 1)));
    assert_eq!((&*first.next[0].how, &*first.next[0].name), ("calls", "go"));
    assert_eq!(first.next[1].when.as_deref(), Some("off"));
}

#[test]
fn a_text_without_the_block_has_no_explanations() {
    for text in ["", "Only words", "```json\n{}\n```", "~ruvi-review"] {
        assert_eq!(explanations(text), None, "{text}");
        assert_eq!(explained_steps(text), None);
    }
    // One that is quoted in another block is not the author's own.
    let quoted = format!("````md\n{}\n````", body(&json!({})));
    assert_eq!(explanations(&quoted), None);
}

/// GitHub ends its lines as Windows does.
#[test]
fn line_ends_of_windows_are_read() {
    let block = json!({"version": 1, "commit": "", "steps": [step("a", &json!([]))]});
    let text = body(&block).replace('\n', "\r\n");
    assert!(explanations(&text).unwrap().is_ok());
}

#[test]
fn what_can_not_be_read_says_why() {
    let ok = json!({"version": 1, "commit": "", "steps": [step("a", &json!([]))]});
    let twice = format!("{}{}", body(&ok), body(&ok));
    assert_eq!(
        explanations(&twice).unwrap().unwrap_err(),
        "there are two of them"
    );
    assert!(why_not(&json!([])).contains("is not right"));
    assert!(why_not(&json!({"version": 2})).contains("version 2, not 1"));
    let same = json!({"version": 1, "commit": "", "steps": [step("a", &json!([])), step("a", &json!([]))]});
    assert!(why_not(&same).contains("same id"));
    let mut backwards = ok.clone();
    backwards["steps"][0]["code"][0]["lines"] = json!([5, 2]);
    assert_eq!(why_not(&backwards), BAD_LINES);
    backwards["steps"][0]["code"][0]["lines"] = json!([0, 2]);
    assert_eq!(why_not(&backwards), BAD_LINES);
    assert!(why_not(&json!({"version": 1, "commit": "", "steps": []})).contains("no step"));
    // Deeper than any reader should follow.
    let deep = format!("```ruvi-review\n{}\n```", "[".repeat(50_000));
    assert!(explanations(&deep).unwrap().is_err());
}

#[test]
fn a_block_has_limits() {
    let many = |count: usize| -> Vec<Value> {
        (0..count)
            .map(|n| step(&n.to_string(), &json!([])))
            .collect()
    };
    let block = |steps: Vec<Value>| json!({"version": 1, "commit": "", "steps": steps});
    assert!(read(&block(many(MAX_STEPS))).is_ok());
    assert!(why_not(&block(many(MAX_STEPS + 1))).contains("more than 64"));
    let places = vec![json!({"path": "a"}); MAX_PLACES + 1];
    let step = json!({"id": "a", "title": "", "code": places});
    assert!(why_not(&block(vec![step])).contains("places in the code"));
    let paths: Vec<Value> = (0..=MAX_PATHS)
        .map(|n| json!({"start": "x", "steps": [n.to_string()]}))
        .collect();
    let mut block = block(many(MAX_PATHS + 1));
    block["paths"] = json!(paths);
    assert!(why_not(&block).contains("paths"));
}

/// Each step is on the map once, and none is lost.
#[test]
fn a_step_is_in_one_path_and_none_is_left_out() {
    let steps: Vec<Value> = ["a", "b", "c"]
        .iter()
        .map(|id| step(id, &json!([])))
        .collect();
    let block = json!({
        "version": 1, "commit": "",
        "paths": [{"start": "x", "steps": ["a", "a", "nope"]}, {"start": "y", "steps": ["a"]}],
        "moved": ["b", "a"], "steps": steps,
    });
    let said = read(&block).unwrap();
    let paths = said.paths.iter().map(|p| (&*p.title, &*p.steps));
    let expected: [(&str, &[usize]); 3] = [("x", &[0]), (MOVED, &[1]), (NOWHERE, &[2])];
    assert_eq!(paths.collect::<Vec<_>>(), expected);
    assert_eq!(said.lost, 1);
}

#[test]
fn words_stay_on_one_line_and_hide_nothing() {
    assert_eq!(clean("a\n\n  b\tc", 40), "a b c");
    assert_eq!(clean("abcdef", 4), "abc…");
    let shown = clean("a\u{202e}b\u{200b}\u{1b}[31m", 80);
    assert!(
        !shown.contains(['\u{202e}', '\u{200b}', '\u{1b}']),
        "{shown}"
    );
}

#[test]
fn the_introduction_is_the_first_thing_the_author_says() {
    let text = "<!-- made: {} -->\n_Requested by **Rue**_\n\n## Why\n\nIt was slow.\nNow it is not.\n\nMore.\n";
    assert_eq!(
        introduction(text).as_deref(),
        Some("It was slow. Now it is not.")
    );
    assert_eq!(introduction("```ruvi-review\nx\n```\n"), None);
}

/// An agent copies it.
#[test]
fn the_example_of_the_help_can_be_read() {
    let help = include_str!("../../docs/keys.md");
    let (_, section) = help.split_once("(`pull-request-explanations`)").unwrap();
    let (_, example) = section.split_once("```json\n").unwrap();
    let (example, _) = example.split_once("```").unwrap();
    let example = read(&serde_json::from_str(example).unwrap()).unwrap();
    assert_eq!((example.steps.len(), example.lost), (4, 0));
    let paths: Vec<_> = example.paths.iter().map(|path| path.steps.len()).collect();
    assert_eq!(paths, [3, 1], "every step is in a path");
}
