use std::fs;

use ruvi_core::coords::ByteIdx;
use ruvi_core::editor::EditorState;
use ruvi_core::review::ReviewLayout as CoreLayout;
use ruvi_core::tx::{ChangeSet, Edit, Transaction, TxOrigin};
use ruvi_protocols::jsonrpc::error_codes;
use ruvi_protocols::plugin::{
    BufferRef, PERMISSION_DENIED, Position, ReviewDecision, ReviewFileChange, ReviewFocusParams,
    ReviewId, ReviewLayout, ReviewProposeParams, STALE_VERSION, TextEdit,
};
use tempfile::tempdir;

use super::*;

fn edit(sl: usize, sc: usize, el: usize, ec: usize, text: &str) -> TextEdit {
    TextEdit {
        start: Position { line: sl, col: sc },
        end: Position { line: el, col: ec },
        text: text.to_owned(),
    }
}

#[test]
fn propose_never_mutates_rope_and_validates_inputs_and_boundaries() {
    let dir = tempdir().unwrap();
    let root = Root::at_real(dir.path().to_path_buf());
    let file_path = dir.path().join("lib.rs");
    fs::write(&file_path, "one\ntwo\nthree\n").unwrap();

    let mut editor = EditorState::new();
    let bid = editor.open_file(&file_path).unwrap();
    let mut reviews = PluginReviews::default();

    // Empty changes -> INVALID_PARAMS
    let empty = ReviewProposeParams {
        title: None,
        description: None,
        layout: ReviewLayout::SideBySide,
        changes: vec![],
        pull_request: None,
        list: None,
    };
    let err = reviews
        .propose("agent", &empty, &mut editor, std::slice::from_ref(&root))
        .unwrap_err();
    assert_eq!(err.code, error_codes::INVALID_PARAMS);

    // Path escaping allowed_roots -> PERMISSION_DENIED
    let escape = ReviewProposeParams {
        title: Some("Escape".into()),
        description: None,
        layout: ReviewLayout::SideBySide,
        changes: vec![ReviewFileChange {
            path: Some("../outside.rs".into()),
            buffer: None,
            version: None,
            delete: false,
            edits: vec![],
            base: None,
        }],
        pull_request: None,
        list: None,
    };
    let err = reviews
        .propose("agent", &escape, &mut editor, std::slice::from_ref(&root))
        .unwrap_err();
    assert_eq!(err.code, PERMISSION_DENIED);

    // Stale version at propose time -> STALE_VERSION
    let stale = ReviewProposeParams {
        title: Some("Stale".into()),
        description: None,
        layout: ReviewLayout::SideBySide,
        changes: vec![ReviewFileChange {
            path: None,
            buffer: Some(BufferRef(bid.0)),
            version: Some(99),
            delete: false,
            edits: vec![edit(0, 0, 0, 3, "ONE")],
            base: None,
        }],
        pull_request: None,
        list: None,
    };
    let err = reviews
        .propose("agent", &stale, &mut editor, std::slice::from_ref(&root))
        .unwrap_err();
    assert_eq!(err.code, STALE_VERSION);

    // Valid propose creates session without touching live buffer.
    let valid = ReviewProposeParams {
        title: Some("Refactor".into()),
        description: Some("Two hunks".into()),
        layout: ReviewLayout::SideBySide,
        changes: vec![ReviewFileChange {
            path: None,
            buffer: Some(BufferRef(bid.0)),
            version: Some(editor.buffer(bid).unwrap().version().0),
            delete: false,
            edits: vec![edit(0, 0, 0, 3, "ONE"), edit(2, 0, 2, 5, "THREE")],
            base: None,
        }],
        pull_request: None,
        list: None,
    };
    let res = reviews
        .propose("agent", &valid, &mut editor, std::slice::from_ref(&root))
        .unwrap();
    assert_eq!(res.review, ReviewId(1));
    assert_eq!(
        editor.buffer(bid).unwrap().rope().to_string(),
        "one\ntwo\nthree\n"
    );
    let snap = reviews.active_snapshot().unwrap();
    assert_eq!(snap.files[0].counts, (0, 0, 2));
}

#[test]
fn apply_commits_single_undoable_transaction_across_multiple_hunks() {
    let dir = tempdir().unwrap();
    let root = Root::at_real(dir.path().to_path_buf());
    let file_path = dir.path().join("code.rs");
    fs::write(&file_path, "alpha\nbeta\ngamma\ndelta\n").unwrap();

    let mut editor = EditorState::new();
    let bid = editor.open_file(&file_path).unwrap();
    let base_ver = editor.buffer(bid).unwrap().version().0;

    let mut reviews = PluginReviews::default();
    let params = ReviewProposeParams {
        title: Some("Multi-hunk".into()),
        description: None,
        layout: ReviewLayout::SideBySide,
        changes: vec![ReviewFileChange {
            path: Some("code.rs".into()),
            buffer: None,
            version: Some(base_ver),
            delete: false,
            edits: vec![edit(0, 0, 0, 5, "ALPHA"), edit(3, 0, 3, 5, "DELTA")],
            base: None,
        }],
        pull_request: None,
        list: None,
    };
    let res = reviews
        .propose("agent", &params, &mut editor, std::slice::from_ref(&root))
        .unwrap();

    // Accept both hunks in the active session and finish.
    reviews.store_mut().active_mut().unwrap().accept_file();
    let resolved = reviews.finish(res.review.0, &mut editor).unwrap();
    assert_eq!(resolved.plugin, "agent");
    assert_eq!(resolved.params.decision, ReviewDecision::Accepted);
    assert_eq!(resolved.params.applied[0].accepted_hunks, 2);
    assert_eq!(resolved.params.applied[0].rejected_hunks, 0);
    assert_eq!(
        editor.buffer(bid).unwrap().rope().to_string(),
        "ALPHA\nbeta\ngamma\nDELTA\n"
    );

    // One single undo step reverts BOTH hunks back to original text!
    let undone = editor.undo_active().unwrap();
    assert!(undone.is_some());
    assert_eq!(
        editor.buffer(bid).unwrap().rope().to_string(),
        "alpha\nbeta\ngamma\ndelta\n"
    );
}

#[test]
fn stale_version_guard_refuses_apply_when_buffer_modified_mid_review() {
    let dir = tempdir().unwrap();
    let root = Root::at_real(dir.path().to_path_buf());
    let file_path = dir.path().join("drift.rs");
    fs::write(&file_path, "hello\nworld\n").unwrap();

    let mut editor = EditorState::new();
    let bid = editor.open_file(&file_path).unwrap();

    let mut reviews = PluginReviews::default();
    let params = ReviewProposeParams {
        title: Some("Drift".into()),
        description: None,
        layout: ReviewLayout::SideBySide,
        changes: vec![ReviewFileChange {
            path: None,
            buffer: Some(BufferRef(bid.0)),
            version: None,
            delete: false,
            edits: vec![edit(0, 0, 0, 5, "HELLO")],
            base: None,
        }],
        pull_request: None,
        list: None,
    };
    let res = reviews
        .propose("agent", &params, &mut editor, std::slice::from_ref(&root))
        .unwrap();
    reviews.store_mut().active_mut().unwrap().accept_hunk();

    // User edits the buffer while review is open -> buffer version increments.
    let tx = Transaction::new(
        ChangeSet::single(
            Edit::new(ByteIdx(6), ByteIdx(11), "ruvi"),
            editor.buffer(bid).unwrap().rope(),
        )
        .unwrap(),
        None,
        None,
        None,
        TxOrigin::User,
    );
    editor.commit_buffer(bid, tx).unwrap();

    let err = reviews.finish(res.review.0, &mut editor).unwrap_err();
    assert_eq!(err.code, STALE_VERSION);
    // Buffer still has user's edit untouched and session was not dropped.
    assert_eq!(
        editor.buffer(bid).unwrap().rope().to_string(),
        "hello\nruvi\n"
    );
    assert!(reviews.store().active().is_some());
}

#[test]
fn review_focus_updates_file_hunk_layout_note_and_enforces_owner() {
    let dir = tempdir().unwrap();
    let root = Root::at_real(dir.path().to_path_buf());
    fs::write(dir.path().join("a.rs"), "a1\na2\na3\n").unwrap();
    fs::write(dir.path().join("b.rs"), "b1\nb2\n").unwrap();

    let mut editor = EditorState::new();
    let mut reviews = PluginReviews::default();
    let params = ReviewProposeParams {
        title: Some("Focus".into()),
        description: None,
        layout: ReviewLayout::SideBySide,
        changes: vec![
            ReviewFileChange {
                path: Some("a.rs".into()),
                buffer: None,
                version: None,
                delete: false,
                edits: vec![edit(0, 0, 0, 2, "A1"), edit(2, 0, 2, 2, "A3")],
                base: None,
            },
            ReviewFileChange {
                path: Some("b.rs".into()),
                buffer: None,
                version: None,
                delete: false,
                edits: vec![edit(0, 0, 0, 2, "B1")],
                base: None,
            },
        ],
        pull_request: None,
        list: None,
    };
    let res = reviews
        .propose("agent", &params, &mut editor, std::slice::from_ref(&root))
        .unwrap();

    // Another plugin cannot focus this review.
    let err = reviews
        .focus(
            "intruder",
            &ReviewFocusParams {
                review: res.review,
                file: Some("b.rs".into()),
                hunk: Some(0),
                layout: None,
                note: None,
            },
            &mut editor,
        )
        .unwrap_err();
    assert_eq!(err.code, error_codes::INVALID_PARAMS);

    // Owning plugin jumps to b.rs, switches to Inline, sets note.
    reviews
        .focus(
            "agent",
            &ReviewFocusParams {
                review: res.review,
                file: Some("b.rs".into()),
                hunk: Some(0),
                layout: Some(ReviewLayout::Inline),
                note: Some("Check bounds".into()),
            },
            &mut editor,
        )
        .unwrap();
    let snap = reviews.active_snapshot().unwrap();
    assert_eq!(snap.active_file, 1);
    assert_eq!(snap.active_hunk, 0);
    assert_eq!(snap.layout, CoreLayout::Inline);
    assert_eq!(snap.note.as_deref(), Some("Check bounds"));

    // Empty note clears banner.
    reviews
        .focus(
            "agent",
            &ReviewFocusParams {
                review: res.review,
                file: Some("a.rs".into()),
                hunk: Some(1),
                layout: None,
                note: Some(String::new()),
            },
            &mut editor,
        )
        .unwrap();
    let snap = reviews.active_snapshot().unwrap();
    assert_eq!(snap.active_file, 0);
    assert_eq!(snap.active_hunk, 1);
    assert_eq!(snap.note, None);
}

/// A change of `disk.rs`, which is in no buffer.
fn disk_change(edit: TextEdit) -> ReviewFileChange {
    ReviewFileChange {
        path: Some("disk.rs".into()),
        buffer: None,
        version: None,
        delete: false,
        edits: vec![edit],
        base: None,
    }
}

#[test]
fn cancel_unopened_file_save_and_plugin_drop() {
    let dir = tempdir().unwrap();
    let root = Root::at_real(dir.path().to_path_buf());
    let open_path = dir.path().join("open.rs");
    let disk_path = dir.path().join("disk.rs");
    fs::write(&open_path, "stay\n").unwrap();
    fs::write(&disk_path, "old\n").unwrap();

    let mut editor = EditorState::new();
    let bid = editor.open_file(&open_path).unwrap();
    let mut reviews = PluginReviews::default();

    // 1. Cancel emits Rejected with zero buffer mutation.
    let r1 = reviews
        .propose(
            "p1",
            &ReviewProposeParams {
                title: Some("Cancel me".into()),
                description: None,
                layout: ReviewLayout::SideBySide,
                changes: vec![ReviewFileChange {
                    path: None,
                    buffer: Some(BufferRef(bid.0)),
                    version: None,
                    delete: false,
                    edits: vec![edit(0, 0, 0, 4, "CHANGED")],
                    base: None,
                }],
                pull_request: None,
                list: None,
            },
            &mut editor,
            std::slice::from_ref(&root),
        )
        .unwrap();
    let cancelled = reviews.cancel(r1.review.0, &mut editor).unwrap();
    assert_eq!(cancelled.params.review, r1.review);
    assert_eq!(cancelled.params.decision, ReviewDecision::Rejected);
    assert_eq!(cancelled.params.applied[0].accepted_hunks, 0);
    assert_eq!(cancelled.params.applied[0].rejected_hunks, 1);
    assert_eq!(editor.buffer(bid).unwrap().rope().to_string(), "stay\n");

    // 2. Unopened file apply writes atomically to disk.
    let r2 = reviews
        .propose(
            "p2",
            &ReviewProposeParams {
                title: Some("Disk edit".into()),
                description: None,
                layout: ReviewLayout::Inline,
                changes: vec![disk_change(edit(0, 0, 0, 3, "NEW"))],
                pull_request: None,
                list: None,
            },
            &mut editor,
            std::slice::from_ref(&root),
        )
        .unwrap();
    reviews.store_mut().active_mut().unwrap().accept_file();
    let resolved = reviews.finish(r2.review.0, &mut editor).unwrap();
    assert_eq!(resolved.params.review, r2.review);
    assert_eq!(resolved.params.decision, ReviewDecision::Accepted);
    assert_eq!(fs::read_to_string(&disk_path).unwrap(), "NEW\n");

    // 3. Plugin crash drops only that plugin's open reviews.
    let _ = reviews
        .propose(
            "crasher",
            &ReviewProposeParams {
                title: Some("Drop".into()),
                description: None,
                layout: ReviewLayout::SideBySide,
                changes: vec![disk_change(edit(0, 0, 0, 3, "X"))],
                pull_request: None,
                list: None,
            },
            &mut editor,
            std::slice::from_ref(&root),
        )
        .unwrap();
    let _ = reviews
        .propose(
            "keeper",
            &ReviewProposeParams {
                title: Some("Keep".into()),
                description: None,
                layout: ReviewLayout::SideBySide,
                changes: vec![disk_change(edit(0, 0, 0, 3, "Y"))],
                pull_request: None,
                list: None,
            },
            &mut editor,
            std::slice::from_ref(&root),
        )
        .unwrap();
    assert_eq!(reviews.drop_plugin("crasher", &mut editor), 1);
    assert_eq!(reviews.store().sessions().len(), 1);
    assert_eq!(reviews.store().sessions()[0].plugin, "keeper");
    assert!(!reviews.retain_plugins(|p| p == "keeper"));
    assert!(reviews.retain_plugins(|_| false));
    assert_eq!(reviews.store().sessions(), []);
}
