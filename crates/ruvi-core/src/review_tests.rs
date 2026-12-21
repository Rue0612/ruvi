use std::path::PathBuf;

use super::*;

fn two_hunk_file() -> ReviewFile {
    ReviewFile::from_texts(
        PathBuf::from("src/lib.rs"),
        Some(BufferId(1)),
        Some(3),
        "alpha\nbeta\ngamma\ndelta\nepsilon\n",
        "ALPHA\nbeta\ngamma\ndelta\nEPSILON\nextra\n",
    )
}

fn second_file() -> ReviewFile {
    ReviewFile::from_texts(
        PathBuf::from("src/main.rs"),
        Some(BufferId(2)),
        Some(1),
        "fn main() {}\n",
        "fn main() {\n    println!(\"hi\");\n}\n",
    )
}

fn mk_session(
    plugin: &str,
    title: &str,
    layout: ReviewLayout,
    files: Vec<ReviewFile>,
) -> ReviewSession {
    ReviewSession {
        id: 1,
        plugin: plugin.into(),
        title: title.into(),
        layout,
        files,
        ..ReviewSession::default()
    }
}

#[test]
fn hunk_accept_reject_and_partial_reconstruction() {
    let mut session = mk_session(
        "agent",
        "Refactor",
        ReviewLayout::SideBySide,
        vec![two_hunk_file()],
    );
    assert_eq!(session.files[0].hunks.len(), 2);
    assert!(!session.all_decided());
    assert_eq!(session.summary_decision(), ReviewDecision::Rejected);

    assert!(session.accept_hunk());
    assert!(session.next_hunk());
    assert_eq!(session.active_hunk, 1);
    assert!(session.reject_hunk());

    assert!(session.all_decided());
    assert_eq!(session.summary_decision(), ReviewDecision::Partial);
    assert_eq!(
        session.reconstruct_final_text(0).as_deref(),
        Some("ALPHA\nbeta\ngamma\ndelta\nepsilon\n")
    );

    assert!(session.accept_hunk());
    assert_eq!(session.summary_decision(), ReviewDecision::Accepted);
    assert_eq!(
        session.reconstruct_final_text(0).as_deref(),
        Some("ALPHA\nbeta\ngamma\ndelta\nEPSILON\nextra\n")
    );
}

#[test]
fn accept_file_and_reject_file_update_every_hunk() {
    let mut session = mk_session(
        "agent",
        "Whole file",
        ReviewLayout::SideBySide,
        vec![two_hunk_file(), second_file()],
    );

    session.accept_file();
    assert_eq!(session.files[0].hunk_counts(), (2, 0, 0));
    assert_eq!(session.files[1].hunk_counts(), (0, 0, 1));
    assert_eq!(session.summary_decision(), ReviewDecision::Partial);

    assert!(session.next_file());
    assert_eq!(session.active_file, 1);
    session.reject_file();
    assert_eq!(session.files[1].hunk_counts(), (0, 1, 0));
    assert_eq!(
        session.reconstruct_final_text(1).as_deref(),
        Some("fn main() {}\n")
    );
    assert!(session.all_decided());

    assert!(session.prev_file());
    session.reject_file();
    assert_eq!(session.summary_decision(), ReviewDecision::Rejected);
    assert_eq!(
        session.reconstruct_final_text(0).as_deref(),
        Some("alpha\nbeta\ngamma\ndelta\nepsilon\n")
    );
}

#[test]
fn hunk_navigation_crosses_files_and_stops_at_ends() {
    let mut session = mk_session(
        "agent",
        "Nav",
        ReviewLayout::SideBySide,
        vec![two_hunk_file(), second_file()],
    );

    assert!(!session.prev_hunk());
    assert_eq!((session.active_file, session.active_hunk), (0, 0));

    assert!(session.next_hunk());
    assert_eq!((session.active_file, session.active_hunk), (0, 1));

    assert!(session.next_hunk());
    assert_eq!((session.active_file, session.active_hunk), (1, 0));

    assert!(!session.next_hunk());
    assert_eq!((session.active_file, session.active_hunk), (1, 0));

    assert!(session.prev_hunk());
    assert_eq!((session.active_file, session.active_hunk), (0, 1));

    assert!(session.prev_hunk());
    assert_eq!((session.active_file, session.active_hunk), (0, 0));
}

#[test]
fn live_layout_toggle_preserves_decisions_cursor_and_note() {
    let mut session = mk_session(
        "agent",
        "Toggle",
        ReviewLayout::SideBySide,
        vec![two_hunk_file()],
    );
    session.accept_hunk();
    session.next_hunk();
    session.reject_hunk();
    session.note = Some("Check edge case".into());

    let before_hunks = session.files[0].hunks.clone();
    let before_active = (session.active_file, session.active_hunk);
    let before_note = session.note.clone();

    assert_eq!(session.toggle_layout(), ReviewLayout::Inline);
    assert_eq!(session.files[0].hunks, before_hunks);
    assert_eq!((session.active_file, session.active_hunk), before_active);
    assert_eq!(session.note, before_note);

    let snap = session.snapshot();
    assert_eq!(snap.layout, ReviewLayout::Inline);
    assert_eq!(snap.active_decision, Some(HunkDecision::Rejected));

    assert_eq!(session.toggle_layout(), ReviewLayout::SideBySide);
    assert_eq!(session.files[0].hunks, before_hunks);
    assert_eq!((session.active_file, session.active_hunk), before_active);
    assert_eq!(session.note, before_note);

    assert_eq!(session.snapshot().layout, ReviewLayout::SideBySide);
}

#[test]
fn focus_updates_file_hunk_layout_and_note_atomically() {
    let mut session = mk_session(
        "agent",
        "Focus",
        ReviewLayout::SideBySide,
        vec![two_hunk_file(), second_file()],
    );

    session
        .focus(
            Some("main.rs"),
            Some(0),
            Some(ReviewLayout::Inline),
            Some(Some("Watch panic path".into())),
        )
        .unwrap();
    assert_eq!(session.active_file, 1);
    assert_eq!(session.active_hunk, 0);
    assert_eq!(session.layout, ReviewLayout::Inline);
    assert_eq!(session.note.as_deref(), Some("Watch panic path"));

    session
        .focus(Some("src/lib.rs"), Some(1), None, None)
        .unwrap();
    assert_eq!(session.active_file, 0);
    assert_eq!(session.active_hunk, 1);
    assert_eq!(session.note.as_deref(), Some("Watch panic path"));

    session.focus(None, None, None, Some(None)).unwrap();
    assert_eq!(session.note, None);

    assert!(matches!(
        session.focus(
            Some("missing.rs"),
            Some(0),
            Some(ReviewLayout::SideBySide),
            None
        ),
        Err(ReviewError::UnknownFile(_))
    ));
    assert_eq!(session.layout, ReviewLayout::Inline);
    assert!(matches!(
        session.focus(None, Some(99), None, None),
        Err(ReviewError::InvalidHunk { hunk: 99, count: 2 })
    ));
}

/// Editing the proposal keeps the decision of every hunk that still covers
/// the same base lines; a hunk the edit created is pending, and the final
/// text carries the edit.
#[test]
fn edited_proposal_keeps_decisions_of_unchanged_hunks() {
    let mut file = two_hunk_file();
    file.hunks[0].decision = HunkDecision::Accepted;
    file.hunks[1].decision = HunkDecision::Rejected;
    file.set_after_text("Alpha!\nbeta\nGAMMA\ndelta\nEPSILON\nextra\n");
    let decisions: Vec<_> = file.hunks.iter().map(|h| h.decision).collect();
    assert_eq!(
        decisions,
        [
            HunkDecision::Accepted,
            HunkDecision::Pending,
            HunkDecision::Rejected
        ]
    );
    assert_eq!(
        file.reconstruct_final_text(),
        "Alpha!\nbeta\ngamma\ndelta\nepsilon\n"
    );
    assert_eq!(
        file.after_text(),
        "Alpha!\nbeta\nGAMMA\ndelta\nEPSILON\nextra\n"
    );
    assert_eq!(file.before_text(), "alpha\nbeta\ngamma\ndelta\nepsilon\n");
}

/// Rows map to hunks on both sides; a pure insertion belongs to the base
/// row it sits before, and rows outside every hunk to none.
#[test]
fn rows_of_either_side_map_to_their_hunk() {
    let file = two_hunk_file();
    assert_eq!(file.hunk_at_row(DiffSide::Base, 0), Some(0));
    assert_eq!(file.hunk_at_row(DiffSide::Proposed, 0), Some(0));
    assert_eq!(file.hunk_at_row(DiffSide::Base, 2), None);
    assert_eq!(file.hunk_at_row(DiffSide::Proposed, 5), Some(1));
    assert_eq!(file.hunk_row(DiffSide::Proposed, 1), Some(4));
    assert_eq!(file.hunk_row(DiffSide::Base, 9), None);
    let added = ReviewFile::from_texts(PathBuf::from("a"), None, None, "a\nb\n", "a\nx\nb\n");
    assert_eq!(added.hunk_at_row(DiffSide::Base, 1), Some(0));
    assert_eq!(added.hunk_at_row(DiffSide::Proposed, 1), Some(0));
}

#[test]
fn reconstruction_handles_empty_files_and_trailing_newlines() {
    let mut new_file =
        ReviewFile::from_texts(PathBuf::from("new.txt"), None, None, "", "hello\nworld\n");
    assert_eq!(new_file.reconstruct_final_text(), "");
    new_file.hunks[0].decision = HunkDecision::Accepted;
    assert_eq!(new_file.reconstruct_final_text(), "hello\nworld\n");

    let mut no_nl = ReviewFile::from_texts(PathBuf::from("a.txt"), None, None, "a\nb", "a\nB");
    assert_eq!(no_nl.reconstruct_final_text(), "a\nb");
    no_nl.hunks[0].decision = HunkDecision::Accepted;
    assert_eq!(no_nl.reconstruct_final_text(), "a\nB");

    let mut deleted = ReviewFile::from_texts(PathBuf::from("del.txt"), None, None, "gone\n", "");
    deleted.hunks[0].decision = HunkDecision::Accepted;
    assert_eq!(deleted.reconstruct_final_text(), "");
}

#[test]
fn review_store_manages_multiple_sessions_and_plugin_cleanup() {
    let mut store = ReviewStore::default();
    assert_eq!(store.sessions(), []);

    let id1 = store.insert(mk_session(
        "agent-a",
        "Patch 1",
        ReviewLayout::SideBySide,
        vec![two_hunk_file()],
    ));
    let id2 = store.insert(mk_session(
        "agent-b",
        "Patch 2",
        ReviewLayout::Inline,
        vec![second_file()],
    ));
    let id3 = store.insert(mk_session(
        "agent-a",
        "Patch 3",
        ReviewLayout::SideBySide,
        vec![second_file()],
    ));

    assert_eq!(store.sessions().len(), 3);
    assert_eq!(store.active().map(|s| s.id), Some(id3));
    assert!(store.get_mut(id1).is_none_or(|s| s.plugin != "agent-b"));
    assert!(store.get_mut(id1).is_some_and(|s| s.plugin == "agent-a"));

    let removed = store.remove_plugin("agent-a");
    assert_eq!(removed.len(), 2);
    assert_eq!(store.sessions().len(), 1);
    assert_eq!(store.active().map(|s| s.id), Some(id2));

    assert!(store.remove(id2).is_some());
    assert_eq!(store.sessions(), []);
    assert_eq!(store.active(), None);
}

/// A reason is cleaned (control characters, blank ends, length); a blank
/// one is no reason. It stays with its hunk while the hunk keeps its base
/// lines, and goes when an edit changes them or the hunk is accepted.
#[test]
fn rejection_reasons_are_cleaned_and_follow_their_hunk() {
    assert_eq!(clean_reason("  no\u{1b}way \n"), Some("no way".to_owned()));
    assert_eq!(clean_reason(" \t "), None);
    let long = "x".repeat(MAX_REASON_CHARS + 5);
    assert_eq!(
        clean_reason(&long).unwrap().chars().count(),
        MAX_REASON_CHARS
    );

    let mut session = mk_session(
        "agent",
        "R",
        ReviewLayout::SideBySide,
        vec![two_hunk_file()],
    );
    assert!(session.reject_hunk_because("old name".to_owned()));
    assert_eq!(session.reason_of(0, 0), Some("old name"));
    assert_eq!(
        session.snapshot().active_reason.as_deref(),
        Some("old name")
    );
    session.files[0].set_after_text("ALPHA!\nbeta\ngamma\ndelta\nEPSILON\nextra\n");
    assert_eq!(session.reason_of(0, 0), Some("old name"));
    session.files[0].set_after_text("ALPHA!\nBETA\ngamma\ndelta\nEPSILON\nextra\n");
    assert_eq!(session.reason_of(0, 0), None);
    session.reject_file_because("wrong file");
    assert_eq!(session.reason_of(0, 1), Some("wrong file"));
    session.accept_hunk();
    assert_eq!(session.reason_of(0, 0), None);
}
