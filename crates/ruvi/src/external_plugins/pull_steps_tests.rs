//! Tests of finding the steps of an explained pull request in its code.

use super::super::pull_paths::tests::{Explaining, code};
use super::*;

/// A step is about the changes that its lines touch, and what no step has
/// is left for Ruvi's own group.
#[test]
fn changes_no_step_has_are_left() {
    let rig = Explaining::new(&code());
    let explained = rig.explained();
    let left = explained.left.iter().map(|left| (left.file, &*left.hunks));
    // The second change of `ask.rs`, and all of `build.rs`.
    assert_eq!(left.collect::<Vec<_>>(), [(0, &[1][..]), (1, &[0][..])]);
    assert_eq!(explained.empty, 1);
}

#[test]
fn a_branch_is_beside_the_main_way() {
    let rig = Explaining::new(&code());
    let explained = rig.explained();
    let steps = explained
        .steps
        .iter()
        .map(|s| (&*s.number, &*s.title, s.is_side));
    let expected = [
        ("1", "The key", false),
        ("2", "What to ask", false),
        ("2a", "Take off", true),
        ("3", "Draw", false),
        ("4", "The edit", false),
        ("5", "Tests", false),
    ];
    assert_eq!(steps.collect::<Vec<_>>(), expected);
}

#[test]
fn a_name_is_looked_up_at_both_ends() {
    let rig = Explaining::new(&code());
    let explained = rig.explained();
    let names = explained.steps.iter().flat_map(|step| &step.next);
    let names = names.map(|link| (&*link.name, link.is_found));
    let expected = [
        ("sync", true),
        ("draw", true),
        ("take_off", true),
        // Only one end has it.
        ("moved", false),
    ];
    assert_eq!(names.collect::<Vec<_>>(), expected);
    assert_eq!(explained.found_links(), (3, 4));
}

#[test]
fn a_name_is_a_whole_word() {
    assert!(has_word("a.sync(x)", "sync"));
    assert!(has_word("resync(); sync()", "sync"));
    assert!(!has_word("resync(); async_x()", "sync"));
    assert!(!has_word("syncé()", "sync"));
    assert!(has_word("Sync::Hints { }", "Sync::Hints"));
    assert!(!has_word("Sync::HintsAll", "Sync::Hints"));
    // Found everywhere, these would say nothing.
    for nothing in ["", " ", "{", "::"] {
        assert!(!has_word("a :: { }", nothing), "{nothing:?}");
    }
}

/// The text is a stranger's: what it asks to look up has a limit.
#[test]
fn names_are_looked_up_in_a_part_of_a_huge_step() {
    let mut code = code();
    let line = format!("{}\n", "x".repeat(1023));
    code.files[2].after = format!("{}fn sync() {{}}\n", line.repeat(MAX_LOOKED_UP / 1024));
    let rig = Explaining::new(&code);
    assert!(!rig.explained().steps[0].next[0].is_found);
}

#[test]
fn trivial_link_names_never_verify() {
    let lines = [
        "fn parse_review() -> Result<(), ()> { let x = 1; if x == 1 { Ok(()) } else { Err(()) } }"
            .to_owned(),
    ];
    let lookup = Lookup(vec![vec![&lines[..]]]);
    for trivial in ["fn", "let", "if", "Ok", "Err", "self", "return", "ab", "x"] {
        assert!(
            !lookup.has(0, trivial),
            "must reject trivial name {trivial:?}"
        );
    }
    assert!(lookup.has(0, "parse_review"));
}
