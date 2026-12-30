//! The folders of a program and one of its parts, as they are drawn.

use ruvi_core::flow::{FlowDetail, FlowSpan};

use super::*;

/// `net/` with `socket` and `peer`, and `main` in no folder. `main` uses
/// `socket`, which uses `peer`.
fn program() -> FlowOpenSpec {
    let card = |title: &str, folder: Option<&str>| {
        let mut node = node((title.trim_end_matches('/'), 0, 0));
        title.clone_into(&mut node.title);
        node.card = Some(FlowCardState {
            folder: folder.map(str::to_owned),
            detail: vec![FlowDetail {
                text: format!("What {title} does"),
                ..FlowDetail::default()
            }],
            ..FlowCardState::default()
        });
        node
    };
    let net = Some("net");
    FlowOpenSpec {
        nodes: vec![
            card("net/", None),
            card("socket", net),
            card("peer", net),
            card("main", None),
        ],
        edges: [("main", "socket"), ("socket", "peer")]
            .iter()
            .map(edge)
            .collect(),
        folders: vec!["net".to_owned()],
        layout: FlowLayout::Modules,
        summary: vec![FlowSpan {
            text: "app".to_owned(),
            ..FlowSpan::default()
        }],
        ..FlowOpenSpec::default()
    }
}

#[test]
fn a_program_opens_on_its_folders_with_no_lines() {
    let rows = drawn(program(), &[]);
    let shown = rows.join("\n");
    assert!(rows[0].starts_with(" app › net/"), "{shown}");
    assert!(
        shown.contains("net/ ") && shown.contains("▎ main"),
        "{shown}"
    );
    assert!(!shown.contains("socket"), "{shown}");
    assert!(!shown.contains('━') && !shown.contains('╍'), "{shown}");
}

#[test]
fn a_folder_has_its_parts_under_its_name() {
    let rows = drawn(program(), &["net"]);
    let shown = rows.join("\n");
    let row = |text: &str| rows[1..].iter().position(|row| row.contains(text));
    assert!(row("net/") < row("▎ socket"), "{shown}");
    assert!(row("▎ peer").is_some() && row("main").is_none(), "{shown}");
}

#[test]
fn one_part_has_its_lines_and_what_it_does() {
    let rows = drawn(program(), &["net", "socket"]);
    let shown = rows.join("\n");
    assert!(rows[0].starts_with(" app › net/ › socket"), "{shown}");
    for text in [
        "1 part uses socket",
        "socket uses 1 part",
        "What socket does",
    ] {
        assert!(shown.contains(text), "{text}: {shown}");
    }
    let row = |text: &str| rows[1..].iter().position(|row| row.contains(text));
    assert!(row("▎ main") < row("▎ socket"), "{shown}");
    assert!(row("▎ socket") < row("▎ peer"), "{shown}");
    assert!(
        shown.contains(['╏', '╍', '┇']) && shown.contains('┃'),
        "{shown}"
    );
}
