//! The parts of made-up programs, for the tests of their maps.

use super::{
    FlowCardState, FlowDetail, FlowEdgeState, FlowLayout, FlowNodeKind, FlowNodeState,
    FlowOpenSpec, FlowPlace, FlowSession, FlowStore, FlowStyle, FlowTarget,
};

/// A program with these `folders`. Each of `nodes` has its title, which
/// without a slash at its end is its id, its folder and its column from above.
pub(super) fn code(
    folders: &[&str],
    nodes: &[(&str, &str, i16)],
    links: &[(&str, &str)],
) -> FlowSession {
    let node = |(title, folder, column): &(&str, &str, i16)| FlowNodeState {
        id: title.trim_end_matches('/').to_owned(),
        title: (*title).to_owned(),
        body: String::new(),
        kind: FlowNodeKind::Explain,
        target: FlowTarget::None,
        actions: Vec::new(),
        group: None,
        tags: Vec::new(),
        card: Some(FlowCardState {
            folder: (!folder.is_empty()).then(|| (*folder).to_owned()),
            place: (!title.ends_with('/')).then_some(FlowPlace {
                column: *column,
                row: 0,
            }),
            detail: vec![FlowDetail {
                text: format!("What {title} does"),
                ..FlowDetail::default()
            }],
            ..FlowCardState::default()
        }),
    };
    let edge = |(from, to): &(&str, &str)| FlowEdgeState {
        from: (*from).to_owned(),
        to: (*to).to_owned(),
        label: None,
        tags: Vec::new(),
        style: FlowStyle::Default,
    };
    let mut store = FlowStore::new();
    let spec = FlowOpenSpec {
        title: Some("program".to_owned()),
        nodes: nodes.iter().map(node).collect(),
        edges: links.iter().map(edge).collect(),
        folders: folders.iter().map(|id| (*id).to_owned()).collect(),
        layout: FlowLayout::Modules,
        ..FlowOpenSpec::default()
    };
    let id = store.open("p", spec).unwrap();
    store.get(id).unwrap().clone()
}

/// A program whose part `it` is used by `users` and uses `used`.
pub(super) fn linked(users: &[&str], used: &[&str]) -> FlowSession {
    let mut names = vec!["it"];
    for name in users.iter().chain(used) {
        if !names.contains(name) {
            names.push(name);
        }
    }
    let nodes = names.iter().zip(0..).map(|(name, at)| (*name, "", at));
    let nodes: Vec<_> = nodes.collect();
    let links = users.iter().map(|user| (*user, "it"));
    let links: Vec<_> = links.chain(used.iter().map(|part| ("it", *part))).collect();
    code(&[], &nodes, &links)
}
