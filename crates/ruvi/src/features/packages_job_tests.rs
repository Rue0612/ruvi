//! What `:packages` jobs report while they run and after they end.

use super::jobs::{Op, execute};
use super::tests::{Rig, both_wanted, install_alpha};
use super::*;
use ruvi_core::packages::manager::Manager;
use ruvi_protocols::lsp::progress::ProgressKind;

/// The screen can be closed while a job runs, and its result is often only
/// read later: opening the screen must not throw it away.
#[test]
fn a_job_that_failed_while_the_screen_was_closed_still_says_why() {
    let mut rig = Rig::new(both_wanted());
    rig.open();
    let (dirs, (grammars, servers)) = (rig.dirs.clone(), (rig.screen.env.catalogs)());
    let other = Manager::open(&dirs, &grammars, &servers, false).unwrap();
    // The job says that it begins, and can't go on before the screen closed.
    let progress = Arc::clone(&rig.progress);
    let held = progress.lock().unwrap();
    rig.press('i');
    rig.screen.close();
    drop(held);
    rig.wait_idle();
    drop(other);

    rig.open();
    let notice = rig.screen.notice().expect("the reason is gone");
    assert!(notice.contains("Another Ruvi"), "{notice}");

    rig.screen.close();
    rig.open();
    assert_eq!(rig.screen.notice(), None, "it was read already");
}

#[test]
fn updating_all_counts_only_finished_packages_as_done() {
    let rig = Rig::new(both_wanted());
    let job = Job {
        op: Op::Update,
        targets: vec![
            (Kind::Server, "none-a".into()),
            (Kind::Server, "none-b".into()),
        ],
    };
    execute(&rig.screen.env, &job).unwrap();
    let percentages: Vec<Option<u32>> = rig
        .progress
        .lock()
        .unwrap()
        .iter()
        .map(|event| match &event.kind {
            ProgressKind::Report { percentage, .. } => *percentage,
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(percentages, [Some(0), Some(50)]);
}

#[test]
fn a_colon_leaves_the_screen_but_not_a_filter_or_a_question() {
    let colon = KeyPress::char(':');
    let mut rig = Rig::new(both_wanted());
    rig.open();
    assert!(rig.screen.opens_command_line(colon));
    rig.press('/');
    assert!(!rig.screen.opens_command_line(colon));
    rig.screen.close();

    install_alpha(&rig.dirs);
    rig.open();
    rig.press('X');
    assert!(!rig.screen.opens_command_line(colon));
    assert!(!rig.screen.release_keys() && rig.screen.has_focus());
    rig.press('n');
    assert!(rig.screen.release_keys() && !rig.screen.has_focus());
}
