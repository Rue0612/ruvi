//! Tests of the steps that a plugin tells for its map.

use super::*;
use crate::flow::{FlowOpenSpec, FlowStore, FlowUpdateSpec, HOST_NODE_PREFIX};

fn node(id: &str, is_change: bool) -> FlowNodeState {
    FlowNodeState {
        id: id.to_owned(),
        title: format!("file of {id}"),
        body: "Its own words.".to_owned(),
        kind: FlowNodeKind::Explain,
        target: if is_change {
            FlowTarget::Review {
                review: 1,
                file: None,
                hunk: None,
                lines: None,
                layout: None,
            }
        } else {
            FlowTarget::None
        },
        actions: Vec::new(),
        group: Some("src".to_owned()),
        tags: Vec::new(),
        card: None,
    }
}

fn step(title: &str, when: Option<&str>, nodes: &[&str]) -> ToldStep {
    ToldStep {
        title: title.to_owned(),
        when: when.map(str::to_owned),
        nodes: nodes.iter().map(|&id| id.to_owned()).collect(),
    }
}

fn path(title: &str, steps: Vec<ToldStep>) -> ToldPath {
    ToldPath {
        title: title.to_owned(),
        steps,
        ..ToldPath::default()
    }
}

fn open(paths: Vec<ToldPath>) -> Result<(FlowStore, u64), FlowError> {
    let names = ["about", "a", "b", "c", "d"];
    let mut nodes: Vec<_> = names.map(|id| node(id, id != "about")).into();
    nodes.push(node("proof", false));
    nodes[5].group = Some("Checks".to_owned());
    let spec = FlowOpenSpec {
        nodes,
        paths,
        ..FlowOpenSpec::default()
    };
    let mut store = FlowStore::default();
    let id = store.open("agent", spec)?;
    Ok((store, id))
}

/// Each path: its label, and the title and the nodes of each step.
fn shown(session: &FlowSession) -> Vec<String> {
    let paths = &session.paths.as_ref().unwrap().paths;
    let step = |step: &FlowStep| format!("{} {:?}", step.title, step.nodes);
    let path = |path: &FlowPath| {
        let steps: Vec<_> = path.steps.iter().map(step).collect();
        format!("{}: {}", path.label, steps.join(", "))
    };
    paths.iter().map(path).collect()
}

/// Whatever the plugin leaves out, names twice or makes up, each node shows
/// once, and what it left out is in a group of Ruvi's own.
#[test]
fn every_node_is_in_one_step() {
    let steps = vec![
        step("It asks", None, &["c", "a", "about", "nothing"]),
        step("It makes one up", None, &["nowhere"]),
        step("It waits", Some("nobody answers"), &["a", "b"]),
    ];
    let (mut store, id) = open(vec![path("You press a key", steps)]).unwrap();
    let session = store.get_mut(id).unwrap();
    assert!(
        !session.lay_told(),
        "the groups show until a look is chosen"
    );
    session.look = FlowLook::Steps;
    let _ = session.set_host_nodes(vec![node(&format!("{HOST_NODE_PREFIX}rest"), true)]);
    assert!(session.lay_told());
    let rest = format!("{HOST_NODE_PREFIX}rest");
    assert_eq!(
        shown(session),
        [
            r#"You press a key: 1  It asks ["c", "a"], 1a It waits ["b"]"#.to_owned(),
            format!(r#"Not explained: file of d ["d"], file of {rest} ["{rest}"]"#),
            r#"Checks: file of proof ["proof"]"#.to_owned(),
        ]
    );
    assert_eq!(
        session.lesson(),
        ["about", "c", "a", "b", "d", &rest, "proof"]
    );
    assert_eq!(session.group_of("a"), Some("You press a key"));
    let paths = &session.paths.as_ref().unwrap().paths;
    let tells = |path: &FlowPath| path.steps.iter().all(|step| step.only_tells);
    let tells: Vec<bool> = paths.iter().map(tells).collect();
    assert_eq!(tells, [false, false, true], "a check gets no answer");
    session.look = FlowLook::Groups;
    assert!(session.lay_told());
    assert_eq!(session.paths, None);
    assert_eq!(session.group_of("a"), Some("src"));
}

#[test]
fn a_plugin_cant_take_the_name_of_a_group_of_ruvi() {
    for name in ["Not explained", " Not explained ", "Also on this map", ""] {
        let told = vec![path(name, vec![step("It asks", None, &["a"])])];
        assert!(open(told).is_err(), "{name:?}");
    }
    let twice = || path("You search", Vec::new());
    assert!(open(vec![twice(), twice()]).is_err());
}

#[test]
fn there_is_a_limit_of_steps() {
    let steps = |count| (0..count).map(|_| step("It asks", None, &["a"])).collect();
    assert!(open(vec![path("You search", steps(MAX_STEPS))]).is_ok());
    assert!(open(vec![path("You search", steps(MAX_STEPS + 1))]).is_err());
}

/// The steps follow an update: new ones replace them, and none takes them
/// away.
#[test]
fn an_update_replaces_the_steps() {
    let told = || vec![path("You search", vec![step("It asks", None, &["a"])])];
    let (mut store, id) = open(told()).unwrap();
    store.get_mut(id).unwrap().look = FlowLook::Steps;
    assert!(store.get_mut(id).unwrap().lay_told());
    let mut update = |paths| {
        let spec = FlowUpdateSpec {
            paths,
            ..FlowUpdateSpec::default()
        };
        store.update("agent", id, spec).unwrap();
        let session = store.get_mut(id).unwrap();
        let _ = session.lay_told();
        session.paths.is_some()
    };
    assert!(update(None));
    assert!(!update(Some(Vec::new())));
    assert!(update(Some(told())));
}

/// Ruvi's own marks say what can run, whatever the steps say.
#[test]
fn what_can_run_is_over_the_steps() {
    let (mut store, id) = open(vec![path("You search", Vec::new())]).unwrap();
    let session = store.get_mut(id).unwrap();
    session.look = FlowLook::Steps;
    for (at, name) in [(1, "build.rs"), (2, "build.rs"), (3, "ci.yml")] {
        if let FlowTarget::Review { file, .. } = &mut session.nodes[at].target {
            *file = Some(name.into());
        }
    }
    let mut over = |marked: &[&str]| {
        let marks = marked.iter().map(|&id| (id.to_owned(), FlowMark::CanRun));
        let _ = session.set_marks(marks.collect());
        let _ = session.lay_told();
        session.paths.as_ref().unwrap().over.1.text.clone()
    };
    assert_eq!(over(&[]), "");
    assert_eq!(over(&["a", "b"]), "1 file can run on its own");
    assert_eq!(over(&["a", "b", "c"]), "2 files can run on their own");
}

/// A step has no words of its own about its changes: what the nodes say and
/// warn of is always there, as it is now.
#[test]
fn a_step_shows_what_its_nodes_say_and_warn_of() {
    let told = vec![path("You search", vec![step("It asks", None, &["a", "b"])])];
    let (mut store, id) = open(told).unwrap();
    let session = store.get_mut(id).unwrap();
    session.look = FlowLook::Steps;
    let line = |texts: &[(&str, FlowStyle)]| {
        let span = |&(text, style): &(&str, FlowStyle)| FlowSpan {
            text: text.to_owned(),
            style,
            ..FlowSpan::default()
        };
        Some(crate::flow::FlowCardState {
            lines: vec![texts.iter().map(span).collect()],
            ..crate::flow::FlowCardState::default()
        })
    };
    let untested = (" · no test", FlowStyle::Warn);
    session.nodes[1].card = line(&[("~ changed", FlowStyle::Info), untested]);
    session.nodes[2].card = line(&[untested, (" · invisible characters", FlowStyle::Risk)]);
    assert!(session.lay_told());
    let step = &session.paths.as_ref().unwrap().paths[0].steps[0];
    let note: String = step.note.iter().map(|span| span.text.as_str()).collect();
    assert_eq!(note, "no test · invisible characters");
    assert_eq!(
        step.text,
        "file of a\nIts own words.\n\nfile of b\nIts own words."
    );
    session.nodes[1].body = "Two tests use it.".to_owned();
    assert!(session.lay_told(), "a new body shows in its step");
}
