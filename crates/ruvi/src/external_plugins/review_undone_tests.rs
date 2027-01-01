//! `review/undone` on a real file: undo, redo, save, reload and close.

use std::path::PathBuf;

use ruvi_core::coords::ByteIdx;
use ruvi_core::tx::{ChangeSet, Edit, Transaction, TxOrigin};
use ruvi_protocols::plugin::{Position, ReviewFileChange, ReviewProposeParams, TextEdit};

use super::*;
use crate::external_plugins::roots::Root;

const BEFORE: &str = "a\n";
const AFTER: &str = "A\n";
/// What the plugin is told when nothing changed.
const NOTHING: Vec<bool> = Vec::new();

struct Fixture {
    _dir: tempfile::TempDir,
    path: PathBuf,
    editor: EditorState,
    reviews: PluginReviews,
    id: BufferId,
}

impl Fixture {
    /// A finished review whose only change was accepted, in an open file.
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let path = root.join("x.rs");
        std::fs::write(&path, BEFORE).unwrap();
        let mut editor = EditorState::new();
        editor.open_file(&path).unwrap();
        let id = editor.active_buffer_id();
        let mut reviews = PluginReviews::default();
        let edit = TextEdit {
            start: Position { line: 0, col: 0 },
            end: Position { line: 1, col: 0 },
            text: AFTER.to_owned(),
        };
        let params = ReviewProposeParams {
            title: None,
            description: None,
            layout: ruvi_protocols::plugin::ReviewLayout::SideBySide,
            changes: vec![ReviewFileChange {
                path: None,
                buffer: Some(BufferRef(id.0)),
                version: None,
                delete: false,
                edits: vec![edit],
                base: None,
            }],
            pull_request: None,
            list: None,
        };
        let review = reviews.propose("demo", &params, &mut editor, &[Root::at_real(root)]);
        let review = review.unwrap().review.0;
        reviews.store_mut().get_mut(review).unwrap().accept_hunk();
        reviews.finish(review, &mut editor).unwrap();
        let mut fx = Self {
            _dir: dir,
            path,
            editor,
            reviews,
            id,
        };
        assert_eq!(fx.text(), AFTER);
        assert_eq!(fx.told(), NOTHING);
        fx
    }

    /// The accepted code is only in the buffer: undone, saved, redone.
    fn unsaved() -> Self {
        let mut fx = Self::new();
        fx.undo();
        assert_eq!(fx.told(), [true]);
        fx.save();
        assert_eq!(fx.told(), NOTHING);
        fx.redo();
        assert_eq!(fx.told(), [false]);
        fx
    }

    fn text(&self) -> String {
        self.editor.buffer(self.id).unwrap().rope().to_string()
    }

    /// What the plugin is told now, as each file's `undone`.
    fn told(&mut self) -> Vec<bool> {
        let told: Vec<_> = self.reviews.take_undone(&self.editor).collect();
        for (plugin, params) in &told {
            assert_eq!((plugin.as_str(), params.review.0), ("demo", 1));
            assert_eq!(params.files[0].path, self.path.display().to_string());
        }
        told.into_iter()
            .flat_map(|(_, params)| params.files)
            .map(|file| file.undone)
            .collect()
    }

    fn undo(&mut self) {
        self.editor.buffer_mut(self.id).unwrap().undo().unwrap();
    }

    fn redo(&mut self) {
        self.editor.buffer_mut(self.id).unwrap().redo().unwrap();
    }

    fn save(&mut self) {
        let text = self.text();
        std::fs::write(&self.path, text).unwrap();
        self.editor.buffer_mut(self.id).unwrap().mark_saved();
    }

    fn type_text(&mut self) {
        let buf = self.editor.buffer_mut(self.id).unwrap();
        let edit = Edit::new(ByteIdx(0), ByteIdx(0), "typed ");
        let changes = ChangeSet::single(edit, buf.rope()).unwrap();
        let tx = Transaction::new(changes, None, None, None, TxOrigin::User);
        buf.commit(tx).unwrap();
    }

    fn close(&mut self) {
        self.editor.delete_buffer(self.id, true).unwrap();
    }
}

#[test]
fn undo_and_redo_are_told_once_each() {
    let mut fx = Fixture::new();
    fx.type_text();
    assert_eq!(fx.told(), NOTHING, "the code is still there");
    fx.undo();
    assert_eq!(fx.told(), NOTHING);
    fx.undo();
    assert_eq!(fx.told(), [true]);
    assert_eq!(fx.told(), NOTHING);
    fx.redo();
    assert_eq!(fx.told(), [false]);
    fx.undo();
    fx.redo();
    assert_eq!(fx.told(), NOTHING, "nothing changed since the last time");
}

#[test]
fn closing_an_unsaved_file_is_told() {
    let mut fx = Fixture::unsaved();
    fx.close();
    assert_eq!(fx.told(), [true]);
    assert_eq!(fx.reviews.accepted_owners().count(), 0);
}

#[test]
fn closing_a_saved_file_is_not() {
    let mut fx = Fixture::new();
    fx.close();
    assert_eq!(fx.told(), NOTHING);
    assert_eq!(fx.reviews.accepted_owners().count(), 0);
}

/// The disk still has what was undone, so closing brings it back.
#[test]
fn closing_goes_back_to_what_is_on_disk() {
    let mut fx = Fixture::new();
    fx.undo();
    assert_eq!(fx.told(), [true]);
    fx.type_text();
    assert_eq!(fx.told(), NOTHING);
    fx.close();
    assert_eq!(fx.told(), [false]);
}

#[test]
fn reading_the_file_again_drops_unsaved_code() {
    let mut fx = Fixture::unsaved();
    fx.editor.reload_buffer_from_disk(fx.id).unwrap();
    assert_eq!(fx.text(), BEFORE);
    assert_eq!(fx.told(), [true]);

    let mut fx = Fixture::new();
    fx.editor.reload_buffer_from_disk(fx.id).unwrap();
    assert_eq!(fx.told(), NOTHING, "the disk has it");
}

/// Undone and replaced by other text, then saved: `g-` still finds it.
#[test]
fn code_undone_and_typed_over_is_told_when_it_comes_back() {
    let mut fx = Fixture::new();
    let accepted = fx.editor.active_buffer().change_number();
    fx.undo();
    assert_eq!(fx.told(), [true]);
    fx.type_text();
    fx.save();
    assert_eq!(fx.told(), NOTHING);
    fx.editor.go_to_change(accepted).unwrap();
    assert_eq!(fx.told(), [false]);
}

#[test]
fn a_stopped_plugin_is_not_told() {
    let mut fx = Fixture::new();
    fx.reviews.drop_plugin("demo", &mut fx.editor);
    fx.undo();
    assert_eq!(fx.told(), NOTHING);
}
