//! A file under review that changes on disk before the review finishes is
//! never overwritten (decision 0039).

use std::fs;
use std::path::PathBuf;

use ruvi_core::editor::EditorState;
use ruvi_protocols::plugin::{
    Position, ReviewAppliedFile, ReviewDecision, ReviewFileChange, ReviewId, ReviewLayout,
    ReviewProposeParams, STALE_VERSION, TextEdit,
};
use tempfile::{TempDir, tempdir};

use super::PluginReviews;

const BASE: &str = "one\ntwo\n";
const MINE: &str = "one\ntwo\nmine\n";

/// A change that puts `NEW` before the first line of `path`.
fn change(path: &str) -> ReviewFileChange {
    ReviewFileChange {
        path: Some(path.to_owned()),
        buffer: None,
        version: None,
        delete: false,
        edits: vec![TextEdit {
            start: Position { line: 0, col: 0 },
            end: Position { line: 0, col: 0 },
            text: "NEW\n".to_owned(),
        }],
    }
}

/// An accepted review that puts `NEW` before the first line of each file.
struct Accepted {
    dir: TempDir,
    editor: EditorState,
    reviews: PluginReviews,
    id: u64,
}

impl Accepted {
    /// Writes `existing` with [`BASE`], then reviews every file of `paths`.
    fn new(existing: &[&str], paths: &[&str]) -> Self {
        let dir = tempdir().unwrap();
        for path in existing {
            fs::write(dir.path().join(path), BASE).unwrap();
        }
        let mut review = Self {
            dir,
            editor: EditorState::new(),
            reviews: PluginReviews::default(),
            id: 0,
        };
        review.propose(paths.iter().map(|path| change(path)).collect());
        review
    }

    /// Opens a review of `changes`, every change of it accepted.
    fn propose(&mut self, changes: Vec<ReviewFileChange>) {
        let params = ReviewProposeParams {
            title: None,
            description: None,
            layout: ReviewLayout::SideBySide,
            changes,
        };
        let roots = [self.dir.path().to_path_buf()];
        let ReviewId(id) = self
            .reviews
            .propose("agent", &params, &mut self.editor, &roots)
            .unwrap()
            .review;
        for file in &mut self.reviews.store_mut().active_mut().unwrap().files {
            for hunk in &mut file.hunks {
                hunk.decision = ruvi_core::review::HunkDecision::Accepted;
            }
        }
        self.id = id;
    }

    fn finish(&mut self) -> ReviewAppliedFile {
        let done = self.reviews.finish(self.id, &mut self.editor).unwrap();
        done.params.applied[0].clone()
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.path(name)).unwrap()
    }

    /// Finishing is refused with `why`, and the review stays open.
    #[track_caller]
    fn refused(&mut self, why: &str) {
        let err = self.reviews.finish(self.id, &mut self.editor).unwrap_err();
        assert_eq!(err.message, why);
        assert_eq!(err.code, STALE_VERSION);
        assert!(self.reviews.store().active().is_some());
        assert!(self.reviews.tab_of(self.id).is_some());
    }
}

#[test]
fn a_file_changed_on_disk_is_kept_and_no_other_file_is_written() {
    let mut review = Accepted::new(&["a.rs", "b.rs"], &["a.rs", "b.rs"]);
    fs::write(review.path("b.rs"), MINE).unwrap();
    review.refused("b.rs changed on disk; reject it to apply the rest");
    assert_eq!(
        (review.read("a.rs"), review.read("b.rs")),
        (BASE.into(), MINE.into())
    );

    // Rejecting that file applies the others.
    let session = review.reviews.store_mut().active_mut().unwrap();
    session.files[1].hunks[0].decision = ruvi_core::review::HunkDecision::Rejected;
    let done = review
        .reviews
        .finish(review.id, &mut review.editor)
        .unwrap();
    assert_eq!(done.params.decision, ReviewDecision::Partial);
    assert_eq!(review.read("a.rs"), "NEW\none\ntwo\n");
    assert_eq!(review.read("b.rs"), MINE);
}

/// A change of only the line endings or the byte order mark counts too.
#[test]
fn a_change_the_text_does_not_show_counts() {
    for bytes in ["one\r\ntwo\r\n", "\u{feff}one\ntwo\n"] {
        let mut review = Accepted::new(&["a.rs"], &["a.rs"]);
        fs::write(review.path("a.rs"), bytes).unwrap();
        review.refused("a.rs changed on disk");
        assert_eq!(review.read("a.rs"), bytes);
    }
}

#[test]
fn a_file_written_again_with_the_same_text_is_no_change() {
    let mut review = Accepted::new(&["a.rs"], &["a.rs"]);
    fs::write(review.path("tmp"), BASE).unwrap();
    fs::rename(review.path("tmp"), review.path("a.rs")).unwrap();
    review
        .reviews
        .finish(review.id, &mut review.editor)
        .unwrap();
    assert_eq!(review.read("a.rs"), "NEW\none\ntwo\n");
}

#[test]
fn a_deleted_file_is_not_brought_back() {
    let mut review = Accepted::new(&["a.rs"], &["a.rs"]);
    fs::remove_file(review.path("a.rs")).unwrap();
    review.refused("a.rs was deleted on disk");
    assert!(!review.path("a.rs").exists());
}

#[test]
fn a_new_file_that_appeared_meanwhile_is_kept() {
    for text in [MINE, ""] {
        let mut review = Accepted::new(&[], &["new.rs"]);
        fs::write(review.path("new.rs"), text).unwrap();
        review.refused("new.rs was created on disk");
        assert_eq!(review.read("new.rs"), text);
    }
}

#[test]
fn a_new_file_in_a_new_folder_is_written() {
    let mut review = Accepted::new(&[], &["x/y/new.rs"]);
    review
        .reviews
        .finish(review.id, &mut review.editor)
        .unwrap();
    assert_eq!(review.read("x/y/new.rs"), "NEW\n");
}

#[test]
fn a_folder_in_place_of_the_file_is_refused() {
    let mut review = Accepted::new(&["a.rs"], &["a.rs"]);
    fs::remove_file(review.path("a.rs")).unwrap();
    fs::create_dir(review.path("a.rs")).unwrap();
    review.refused("a.rs is no longer a regular file");
}

/// A link never decides where a review writes, even to a file with the same
/// text, to nothing, or through a folder.
#[cfg(unix)]
#[test]
fn a_link_in_place_of_the_file_or_its_folder_is_never_followed() {
    use std::os::unix::fs::symlink;
    const WHY: &str = "is now behind a link";

    let outside = tempdir().unwrap();
    let target = outside.path().join("a.rs");
    fs::write(&target, BASE).unwrap();
    let mut review = Accepted::new(&["a.rs"], &["a.rs"]);
    fs::remove_file(review.path("a.rs")).unwrap();
    symlink(&target, review.path("a.rs")).unwrap();
    review.refused(&format!("a.rs {WHY}"));

    let mut review = Accepted::new(&[], &["new.rs"]);
    let nowhere = outside.path().join("nowhere.rs");
    symlink(&nowhere, review.path("new.rs")).unwrap();
    review.refused(&format!("new.rs {WHY}"));
    assert!(!nowhere.exists());

    let mut review = Accepted::new(&[], &["sub/a.rs"]);
    symlink(outside.path(), review.path("sub")).unwrap();
    review.refused(&format!("sub/a.rs {WHY}"));
    assert_eq!(fs::read_to_string(&target).unwrap(), BASE);
}

/// Two changes of one file: the second finds what the first wrote, which is
/// what a write during the finish looks like. The review stays open, and
/// finishing without that change takes the first as done.
#[test]
fn a_file_changed_while_finishing_is_kept_and_the_review_can_go_on() {
    let mut review = Accepted::new(&["a.rs", "b.rs"], &["a.rs", "a.rs", "b.rs"]);
    review.refused(
        "a.rs changed on disk; reject it to apply the rest; \
         already applied: a.rs",
    );
    assert_eq!(review.read("a.rs"), "NEW\none\ntwo\n");
    assert_eq!(review.read("b.rs"), BASE);

    let session = review.reviews.store_mut().active_mut().unwrap();
    session.files[1].hunks[0].decision = ruvi_core::review::HunkDecision::Rejected;
    review
        .reviews
        .finish(review.id, &mut review.editor)
        .unwrap();
    assert_eq!(review.read("a.rs"), "NEW\none\ntwo\n");
    assert_eq!(review.read("b.rs"), "NEW\none\ntwo\n");
}

#[test]
fn several_changed_files_are_all_named() {
    let mut review = Accepted::new(&["a.rs", "b.rs", "c.rs"], &["a.rs", "b.rs", "c.rs"]);
    fs::write(review.path("a.rs"), MINE).unwrap();
    fs::remove_file(review.path("c.rs")).unwrap();
    review.refused(
        "a.rs changed on disk, c.rs was deleted on disk; \
         reject them to apply the rest",
    );
}

/// The first finish leaves the buffer it saved through, which the user
/// never saw.
#[test]
fn every_later_review_of_a_file_is_saved_too() {
    let mut review = Accepted::new(&["a.rs"], &["a.rs"]);
    let buffer = review.finish().buffer;
    for (by_buffer, lines) in [(false, 2), (true, 3)] {
        let mut next = change("a.rs");
        if by_buffer {
            (next.path, next.buffer) = (None, buffer);
        }
        review.propose(vec![next]);
        assert_eq!(review.finish().buffer, buffer);
        assert_eq!(review.read("a.rs"), "NEW\n".repeat(lines) + BASE);
    }
    assert!(!review.editor.any_dirty());
}

/// Once shown, the buffer is the user's: they decide when it is written.
#[test]
fn a_file_the_user_opened_after_a_review_is_left_unsaved() {
    let mut review = Accepted::new(&["a.rs"], &["a.rs"]);
    review.finish();
    review.editor.open_file(&review.path("a.rs")).unwrap();
    review.editor.open_text("", None);
    review.propose(vec![change("a.rs")]);
    review.finish();
    assert_eq!(review.read("a.rs"), "NEW\n".to_owned() + BASE);
    assert!(review.editor.any_dirty());
}

/// The unseen buffer can be older than the file, which is what is reviewed.
#[test]
fn a_file_changed_between_two_reviews_is_saved_as_it_is_now() {
    let mut review = Accepted::new(&["a.rs"], &["a.rs"]);
    review.finish();
    fs::write(review.path("a.rs"), "mine\r\n").unwrap();
    review.propose(vec![change("a.rs")]);
    review.finish();
    assert_eq!(review.read("a.rs"), "NEW\r\nmine\r\n");
    assert!(!review.editor.any_dirty());
}
