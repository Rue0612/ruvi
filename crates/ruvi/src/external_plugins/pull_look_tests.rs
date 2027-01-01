//! Tests of the two looks of an explained pull request.

use ruvi_core::flow::map::MapZoom;

use super::super::map_actions::NEXT_NODE;
use super::super::pull_paths::tests::{Explaining, code};
use super::super::review_actions::{ACCEPT_HUNK, ReviewCommand, TOGGLE_VIEW};
use super::*;
use crate::config::ReviewMap;

fn switch(rig: &mut Explaining) {
    let done = rig.ui.review_command(TOGGLE_VIEW, "", &mut rig.editor);
    assert_eq!(done, ReviewCommand::Done(None));
}

fn has_steps(rig: &Explaining) -> bool {
    rig.ui.flows.sessions()[0].paths.is_some()
}

fn accepted(rig: &Explaining) -> (usize, usize) {
    let tally = rig.ui.reviews.tally(rig.review());
    (tally.accepted, tally.pending)
}

/// The same file stays open, and the answers are the same in both looks.
#[test]
fn a_key_switches_between_steps_and_folders() {
    let mut rig = Explaining::new(&code());
    rig.enter();
    let _ = rig.answer(ACCEPT_HUNK, "");
    assert_eq!(rig.shown(), "2 What to ask");
    assert_eq!(accepted(&rig), (1, 7));
    switch(&mut rig);
    assert!(!has_steps(&rig));
    assert_eq!(rig.shown(), "ask.rs");
    assert_eq!(rig.root().title, "Show hints");
    assert_eq!(accepted(&rig), (1, 6), "files");
    let (_, listed) = rig.ui.reviews.progress("o/r", 426).unwrap();
    assert_eq!(listed.pending, 7, "the list goes on counting steps");
    let _ = rig.ui.map_command(NEXT_NODE, &mut rig.editor);
    assert_eq!(rig.shown(), "build.rs");
    switch(&mut rig);
    assert!(has_steps(&rig));
    let (_, view) = rig.ui.maps.view_mut(rig.editor.active_tab_id()).unwrap();
    assert_eq!(view.zoom, MapZoom::Part, "the selected step has its text");
    assert_eq!(rig.root().title, "About this pull request");
    assert_eq!(rig.shown(), "build.rs");
    assert_eq!(accepted(&rig), (1, 7));
}

/// A yes to a file counts for its steps only once all of it showed.
#[test]
fn a_switch_answers_nothing() {
    let mut rig = Explaining::new(&code());
    rig.enter();
    let before = accepted(&rig);
    switch(&mut rig);
    let now = rig.ui.review_command(ACCEPT_HUNK, "", &mut rig.editor);
    assert!(
        matches!(&now, ReviewCommand::Done(Some(said)) if said.contains("read it")),
        "{now:?}"
    );
    switch(&mut rig);
    assert_eq!(accepted(&rig), before);
}

#[test]
fn the_look_to_start_with_is_an_option() {
    let config: crate::config::RuviConfig = toml::from_str("review_map = \"folders\"").unwrap();
    assert_eq!(config.review_map, ReviewMap::Folders);
    let mut rig = Explaining::new(&code());
    rig.ui.reviews.readings.set_look(config.review_map);
    let mut next = code();
    next.number += 1;
    let _ = rig.ui.read_pull(next, true, &mut rig.editor);
    assert!(rig.ui.flows.sessions()[1].paths.is_none());
}

#[test]
fn files_that_nobody_explained_have_one_look() {
    let mut plain = code();
    plain.text = None;
    let mut rig = Explaining::new(&plain);
    let said = rig.ui.review_command(TOGGLE_VIEW, "", &mut rig.editor);
    assert_eq!(said, ReviewCommand::Done(Some(ONE_LOOK.to_owned())));
}
