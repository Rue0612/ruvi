//! Finishing a review saves the files the user has open too, and never
//! writes over something of theirs (decision 0063).

use std::fs;

use ruvi_core::coords::ByteIdx;
use ruvi_core::editor::BufferId;
use ruvi_core::review::HunkDecision;
use ruvi_core::tx::{ChangeSet, Edit, Transaction, TxOrigin};
use ruvi_protocols::plugin::BufferRef;

use super::disk_tests::{Accepted, BASE, MINE, change};

const DONE: &str = "NEW\none\ntwo\n";

/// An accepted review of `files`, all of them open.
fn open(files: &[&str]) -> (Accepted, Vec<BufferId>) {
    let mut review = Accepted::new(files, files);
    review.reviews.cancel(review.id, &mut review.editor);
    let ids = files
        .iter()
        .map(|file| {
            let id = review.editor.open_file(&review.path(file)).unwrap();
            // Else the next file takes the place of this preview.
            review.editor.pin(id);
            id
        })
        .collect();
    review.propose(files.iter().map(|file| change(file)).collect());
    (review, ids)
}

/// Types `text` at the end of buffer `id`.
fn type_in(review: &mut Accepted, id: BufferId, text: &str) {
    let rope = review.editor.buffer(id).unwrap().rope();
    let end = ByteIdx(rope.len_bytes());
    let changes = ChangeSet::single(Edit::new(end, end, text), rope).unwrap();
    let tx = Transaction::new(changes, None, None, None, TxOrigin::User);
    review.editor.commit_buffer(id, tx).unwrap();
}

fn text(review: &Accepted, id: BufferId) -> String {
    review.editor.buffer(id).unwrap().rope().to_string()
}

#[test]
fn an_open_file_is_saved_and_can_be_undone() {
    let (mut review, ids) = open(&["a.rs"]);
    review.finish();
    assert_eq!(review.read("a.rs"), DONE);
    assert_eq!(text(&review, ids[0]), DONE);
    assert!(!review.editor.any_dirty());
    assert_eq!(review.reviews.take_saved(), ids);

    // One undo takes it back in the buffer; the user decides when to save.
    review.editor.buffer_mut(ids[0]).unwrap().undo().unwrap();
    assert_eq!(text(&review, ids[0]), BASE);
    assert!(review.editor.any_dirty());
    assert_eq!(review.read("a.rs"), DONE);
}

/// `:w` right after must not ask about a file "changed on disk".
#[test]
fn the_file_can_be_saved_again_without_a_question() {
    let (mut review, ids) = open(&["a.rs"]);
    review.finish();
    type_in(&mut review, ids[0], "more\n");
    review.editor.go_to_buffer(ids[0]);
    review.editor.save_active(None, false).unwrap();
    assert_eq!(review.read("a.rs"), DONE.to_owned() + "more\n");
}

#[test]
fn a_file_opened_while_the_review_was_open_is_saved() {
    let mut review = Accepted::new(&["a.rs"], &["a.rs"]);
    review.editor.open_file(&review.path("a.rs")).unwrap();
    review.finish();
    assert_eq!(review.read("a.rs"), DONE);
    assert!(!review.editor.any_dirty());
}

/// The review was made on the text with the user's changes, so both are
/// saved, and the question names the file first.
#[test]
fn unsaved_changes_are_named_and_saved_with_the_review() {
    let (mut review, ids) = open(&["a.rs", "b.rs"]);
    review.reviews.cancel(review.id, &mut review.editor);
    type_in(&mut review, ids[0], "mine\n");
    review.propose(vec![change("a.rs"), change("b.rs")]);
    let session = review.reviews.store_mut().active_mut().unwrap();
    assert_eq!(super::unsaved_files(session, &review.editor), ["a.rs"]);
    session.files[0].hunks[0].decision = HunkDecision::Rejected;
    let none: [&str; 0] = [];
    assert_eq!(super::unsaved_files(session, &review.editor), none);
    session.files[0].hunks[0].decision = HunkDecision::Accepted;
    review.finish();
    assert_eq!(review.read("a.rs"), "NEW\n".to_owned() + MINE);
    assert_eq!(review.read("b.rs"), DONE);
    assert!(!review.editor.any_dirty());
}

/// A file whose changes were all rejected keeps what the user typed unsaved.
#[test]
fn a_rejected_file_is_not_saved() {
    let (mut review, ids) = open(&["a.rs", "b.rs"]);
    review.reviews.cancel(review.id, &mut review.editor);
    type_in(&mut review, ids[0], "mine\n");
    review.propose(vec![change("a.rs"), change("b.rs")]);
    let session = review.reviews.store_mut().active_mut().unwrap();
    session.files[0].hunks[0].decision = HunkDecision::Rejected;
    review.finish();
    assert_eq!(review.read("a.rs"), BASE);
    assert_eq!(text(&review, ids[0]), MINE);
    assert!(review.editor.buffer(ids[0]).unwrap().is_dirty());
    assert_eq!(review.read("b.rs"), DONE);
}

/// What changed under the open file is kept, and nothing at all is applied.
#[test]
fn an_open_file_changed_on_disk_is_kept() {
    let (mut review, ids) = open(&["a.rs", "b.rs"]);
    fs::write(review.path("b.rs"), MINE).unwrap();
    review.refused("b.rs changed on disk; reject it to apply the rest");
    assert_eq!(review.read("a.rs"), BASE);
    assert_eq!(review.read("b.rs"), MINE);
    assert_eq!(text(&review, ids[0]), BASE);

    fs::remove_file(review.path("b.rs")).unwrap();
    review.refused("b.rs was deleted on disk; reject it to apply the rest");
    assert!(!review.path("b.rs").exists());
}

/// `:w` during the review is the user's own change, not someone else's.
#[test]
fn a_file_the_user_saved_during_the_review_is_no_change() {
    let (mut review, ids) = open(&["a.rs"]);
    review.reviews.cancel(review.id, &mut review.editor);
    type_in(&mut review, ids[0], "mine\n");
    review.propose(vec![change("a.rs")]);
    review.editor.go_to_buffer(ids[0]);
    review.editor.save_active(None, false).unwrap();
    review.finish();
    assert_eq!(review.read("a.rs"), "NEW\n".to_owned() + MINE);
}

#[cfg(unix)]
#[test]
fn a_read_only_file_is_never_written() {
    use std::os::unix::fs::PermissionsExt as _;
    let lock = |review: &Accepted| {
        fs::set_permissions(review.path("a.rs"), fs::Permissions::from_mode(0o444)).unwrap();
    };
    let (mut review, ids) = open(&["a.rs"]);
    lock(&review);
    review.refused("a.rs is read-only");
    assert_eq!(text(&review, ids[0]), BASE);
    let mut unopened = Accepted::new(&["a.rs"], &["a.rs"]);
    lock(&unopened);
    unopened.refused("a.rs is read-only");
    assert_eq!(unopened.read("a.rs"), BASE);
}

/// The same file twice: the second save finds what the first wrote, as when
/// another program writes meanwhile. The buffer that wasn't written stays as
/// it was, and finishing again takes the first as done.
#[test]
fn a_save_that_fails_halfway_loses_nothing_and_can_go_on() {
    let (mut review, ids) = open(&["a.rs", "b.rs", "c.rs"]);
    review.reviews.cancel(review.id, &mut review.editor);
    review.propose(vec![
        change("a.rs"),
        change("b.rs"),
        change("b.rs"),
        change("c.rs"),
    ]);
    review.refused(
        "b.rs changed on disk; reject it to apply the rest; \
         already applied: a.rs, b.rs; not applied yet: c.rs",
    );
    assert_eq!(review.reviews.take_saved(), ids[..2]);
    assert_eq!(review.read("a.rs"), DONE);
    assert_eq!(text(&review, ids[0]), DONE);
    assert_eq!(review.read("c.rs"), BASE);
    assert_eq!(text(&review, ids[2]), BASE);

    let session = review.reviews.store_mut().active_mut().unwrap();
    session.files[2].hunks[0].decision = HunkDecision::Rejected;
    review
        .reviews
        .finish(review.id, &mut review.editor)
        .unwrap();
    for file in ["a.rs", "b.rs", "c.rs"] {
        assert_eq!(review.read(file), DONE);
    }
    assert!(!review.editor.any_dirty());
}

/// A plugin may name any open buffer, but a review writes only in the
/// folders the plugin may reach: the rest is left to the user's `:w`.
#[test]
fn a_file_outside_the_project_changes_only_in_its_buffer() {
    let outside = tempfile::tempdir().unwrap();
    let path = outside.path().join("notes.rs");
    fs::write(&path, BASE).unwrap();
    let (mut review, _) = open(&["a.rs"]);
    let notes = review.editor.open_file(&path).unwrap();
    let nameless = review.editor.open_text(BASE, None);
    for id in [notes, nameless] {
        review.reviews.cancel(review.id, &mut review.editor);
        let mut by_buffer = change("");
        (by_buffer.path, by_buffer.buffer) = (None, Some(BufferRef(id.0)));
        review.propose(vec![by_buffer]);
        review.finish();
        assert_eq!(text(&review, id), DONE);
        assert!(review.editor.buffer(id).unwrap().is_dirty());
    }
    assert_eq!(fs::read_to_string(&path).unwrap(), BASE);
    assert_eq!(review.reviews.take_saved(), [] as [BufferId; 0]);
}

/// The link stays a link, and the file it leads to is written, as `:w` does.
#[cfg(unix)]
#[test]
fn a_file_open_through_a_link_in_the_project_is_saved_behind_it() {
    let mut review = Accepted::new(&["a.rs"], &["a.rs"]);
    review.reviews.cancel(review.id, &mut review.editor);
    let link = review.path("link.rs");
    std::os::unix::fs::symlink(review.path("a.rs"), &link).unwrap();
    let id = review.editor.open_file(&link).unwrap();
    let mut by_buffer = change("");
    (by_buffer.path, by_buffer.buffer) = (None, Some(BufferRef(id.0)));
    review.propose(vec![by_buffer]);
    review.finish();
    assert!(link.is_symlink());
    assert_eq!(review.read("a.rs"), DONE);
    assert!(!review.editor.any_dirty());
}

/// The file of a list is the plugin's, which may delete it right away: the
/// user hears nothing about a file they never opened.
#[test]
fn the_file_of_a_list_is_saved_and_not_left_open() {
    let mut review = Accepted::new(&["a.rs"], &["a.rs"]);
    let session = review.reviews.store_mut().active_mut().unwrap();
    session.list = Some("note".to_owned());
    let applied = review.finish();
    assert_eq!((applied.accepted_hunks, applied.buffer), (1, None));
    assert_eq!(review.read("a.rs"), DONE);
    assert_eq!(review.reviews.take_saved(), []);
    let at = review.path("a.rs");
    let mut open = review.editor.buffer_ids();
    assert!(open.all(|id| review.editor.buffer(id).unwrap().path() != Some(&at)));
}
