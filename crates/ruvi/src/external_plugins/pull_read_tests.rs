//! Tests of reading a pull request on its map: what it can't do, what stays,
//! and what the user's notes say.

use std::time::{Duration, Instant};

use ruvi_core::flow::{FlowMark, FlowNodeState};

use super::super::map_actions::{BACK, ENTER, TOGGLE_MAP};
use super::super::map_review::SHOW_CODE_FIRST;
use super::super::pull_comment::CommentWay;
use super::super::pull_end::notes_of;
use super::super::review_actions::{
    ACCEPT_FILE, ACCEPT_HUNK, FINISH, QUIT, REJECT_HUNK_BECAUSE, ReviewCommand,
};
use super::*;

const COLS: u16 = 80;
const ROWS: u16 = 24;
const COMMIT: &str = "0123456789abcdef";

fn file(path: &str, change: CodeChange, before: &str, after: &str) -> CodeFile {
    CodeFile {
        path: path.to_owned(),
        change,
        before: before.to_owned(),
        after: after.to_owned(),
        is_text: true,
        notes: Vec::new(),
    }
}

/// #426: a changed file, one that goes and one that runs by itself.
pub(crate) fn code() -> PullRequestCode {
    PullRequestCode {
        number: 426,
        repository: "o/r".to_owned(),
        base: "main".to_owned(),
        is_usual_base: true,
        subject: "Do it".to_owned(),
        text: None,
        changed_since: None,
        commit: COMMIT.to_owned(),
        files: vec![
            file("build.rs", CodeChange::Added, "", "fn main() {}\n"),
            file("src/a.rs", CodeChange::Changed, "a\nb\nc\n", "A\nb\nC\n"),
            file("src/old.rs", CodeChange::Removed, "gone\n", ""),
        ],
        manifests: BTreeMap::default(),
    }
}

/// What the end of a reading of [`code`] is, with one note.
pub(crate) fn an_end() -> ReadingEnd {
    ReadingEnd {
        repository: code().repository,
        number: 426,
        page: code().page(),
        commit: COMMIT.to_owned(),
        tally: Tally {
            accepted: 1,
            rejected: 1,
            pending: 1,
        },
        unit: FILE,
        notes: vec![("src/a.rs:1".to_owned(), "say why".to_owned())],
        after_last: false,
        comment_way: CommentWay::Nobody,
    }
}

struct Rig {
    ui: PluginUi,
    editor: EditorState,
}

fn rig() -> Rig {
    rig_of(code())
}

fn rig_of(code: PullRequestCode) -> Rig {
    let mut editor = EditorState::new();
    editor.open_text("mine\n", None);
    editor.set_viewport(COLS, ROWS);
    let mut rig = Rig {
        ui: PluginUi::default(),
        editor,
    };
    assert_eq!(rig.open(code), None);
    rig
}

impl Rig {
    fn open(&mut self, code: PullRequestCode) -> Option<String> {
        self.ui.read_pull(code, true, &mut self.editor)
    }

    fn review(&self) -> &ReviewSession {
        &self.ui.reviews.store().sessions()[0]
    }

    fn command(&mut self, id: &str, args: &str) -> ReviewCommand {
        self.ui.review_command(id, args, &mut self.editor)
    }

    /// Answers the file on the screen, after a frame showed all of it.
    fn answer(&mut self, id: &str, args: &str) -> ReviewCommand {
        let long_ago = Instant::now().checked_sub(Duration::from_secs(5)).unwrap();
        self.ui.note_code_shown(&self.editor, long_ago);
        self.command(id, args)
    }

    fn start(&mut self) {
        assert_eq!(self.ui.map_command(ENTER, &mut self.editor), None);
    }

    /// The path of the file on the screen.
    fn shown(&self) -> Option<&str> {
        let code = self.ui.maps.code_in(self.editor.active_tab_id())?;
        let reading = self.ui.reviews.reading(code.review)?;
        Some(&reading.files[code.file].path)
    }

    fn tally(&self) -> (usize, usize, usize) {
        let tally = Tally::of(self.review());
        (tally.accepted, tally.rejected, tally.pending)
    }
}

fn only_read() -> ReviewCommand {
    ReviewCommand::Done(Some(ONLY_READ.to_owned()))
}

#[test]
fn each_file_is_answered_in_turn_and_the_end_shows_the_notes() {
    let mut rig = rig();
    let refused = ReviewCommand::Done(Some(SHOW_CODE_FIRST.to_owned()));
    assert_eq!(rig.command(ACCEPT_HUNK, ""), refused);
    rig.start();
    assert_eq!(rig.shown(), Some("src/a.rs"));
    let _ = rig.answer(REJECT_HUNK_BECAUSE, "say why");
    assert_eq!(rig.tally(), (0, 1, 2));
    assert_eq!(rig.shown(), Some("src/old.rs"));
    let _ = rig.answer(ACCEPT_HUNK, "");
    assert_eq!(rig.shown(), Some("build.rs"));
    let ReviewCommand::EndReading(end) = rig.answer(ACCEPT_HUNK, "") else {
        panic!("the end does not show");
    };
    assert!(end.after_last);
    assert_eq!(end.tally.pending, 0);
    assert_eq!(end.notes, [("src/a.rs:1".to_owned(), "say why".to_owned())]);
}

/// The marks count the manifests of the pull request, and a yes there accepts
/// nothing.
#[test]
fn the_map_marks_what_runs_and_what_was_read() {
    let mut code = code();
    let named = "[package]\nbuild = \"../src/a.rs\"\n";
    code.manifests
        .insert("x/Cargo.toml".to_owned(), named.to_owned());
    let mut rig = rig_of(code);
    rig.start();
    let marks = |rig: &mut Rig| {
        let _ = rig.ui.sync_maps(&mut rig.editor);
        let sizes = super::super::map_tab::sizes(&rig.editor);
        let (flow, tab) = (&rig.ui.flows.sessions()[0], &rig.ui.maps.tabs[0]);
        let map = tab.view.layout(flow, sizes);
        let mark = |node: &FlowNodeState| Some((node.title.clone(), map.find(&node.id)?));
        let boxes = flow.nodes.iter().filter_map(mark);
        let marks = boxes.filter_map(|(name, shown)| Some((name, shown.mark.as_ref()?.mark)));
        marks.collect::<BTreeMap<_, _>>()
    };
    let has = |pairs: &[(&str, FlowMark)]| {
        let owned = pairs.iter().map(|(name, mark)| ((*name).to_owned(), *mark));
        owned.collect::<BTreeMap<_, _>>()
    };
    let can_run = FlowMark::CanRun;
    assert_eq!(
        marks(&mut rig),
        has(&[("a.rs", can_run), ("build.rs", can_run)])
    );
    let _ = rig.answer(REJECT_HUNK_BECAUSE, "say why");
    let _ = rig.answer(ACCEPT_HUNK, "");
    assert_eq!(
        marks(&mut rig),
        has(&[
            ("a.rs", FlowMark::NeedsChange),
            ("build.rs", can_run),
            ("old.rs", FlowMark::LooksGood),
        ])
    );
}

/// The end can be asked for with files left, and nothing there applies,
/// sends or writes.
#[test]
fn a_reading_has_no_way_to_change_anything() {
    let mut rig = rig();
    let ReviewCommand::EndReading(end) = rig.command(FINISH, "") else {
        panic!("not the end of a reading");
    };
    assert_eq!((end.after_last, end.tally.pending), (false, 3));
    assert_eq!(rig.command(ACCEPT_FILE, ""), only_read());
    let review = rig.review().id;
    assert!(rig.review().read_only);
    assert!(rig.ui.reviews.is_read_only(review));
    let told = rig.ui.map_command(TOGGLE_MAP, &mut rig.editor);
    assert_eq!(told.as_deref(), Some(ONLY_READ));
    // No folder of the user's is meant by the path of its files.
    let paths = &rig.review().files;
    assert!(
        paths
            .iter()
            .all(|f| f.path.starts_with("github.com/o/r/pull/426"))
    );
    assert!(paths.iter().all(|f| f.disk.is_none()));
}

/// A plugin asks with `editor/text`; the user's own file is still its to
/// read.
#[test]
fn no_plugin_reads_a_strangers_code() {
    let mut rig = rig();
    let mine = rig.editor.tab_order()[0];
    rig.start();
    let shown = rig.editor.active_buffer_id();
    assert!(rig.ui.is_strangers_code(shown));
    let _ = rig.editor.switch_tab(mine);
    let own = rig.editor.active_buffer_id();
    assert_ne!(own, shown);
    assert!(!rig.ui.is_strangers_code(own));
}

#[test]
fn answers_come_back_with_the_pull_request() {
    let mut rig = rig();
    rig.start();
    let _ = rig.answer(REJECT_HUNK_BECAUSE, "say why");
    let ReviewCommand::Done(Some(told)) = rig.command(QUIT, "") else {
        panic!("it says nothing");
    };
    assert!(
        told.starts_with("Closed #426, 2 of 3 files not read"),
        "{told}"
    );
    assert_eq!(rig.ui.reviews.store().sessions(), []);
    assert_eq!(rig.ui.flows.sessions(), []);
    assert_eq!(rig.editor.tab_order().len(), 1);

    let told = rig.open(code());
    assert_eq!(told.as_deref(), Some("#426: 2 of 3 files wait for you"));
    let end = rig.ui.end_of_reading(rig.review().id, false).unwrap();
    assert_eq!(end.notes, an_end().notes);
}

/// A new commit takes back only the answers on what it changes.
#[test]
fn a_new_commit_asks_again_only_about_what_it_changes() {
    let mut rig = rig();
    rig.start();
    let _ = rig.answer(ACCEPT_HUNK, "");
    let _ = rig.answer(ACCEPT_HUNK, "");
    assert_eq!(rig.tally(), (2, 0, 1));
    assert_eq!(rig.open(code()).as_deref(), Some("#426 has no new commits"));

    let mut newer = code();
    newer.commit = "fedcba9876543210".to_owned();
    newer.files[1].after = "A\nb\nD\n".to_owned();
    let told = rig.open(newer);
    assert_eq!(told.as_deref(), Some("#426: 2 of 3 files wait for you"));
    assert_eq!(rig.ui.reviews.store().sessions().len(), 1);
    assert_eq!(rig.ui.flows.sessions().len(), 1);
    // The reader goes back to where they were before the first map.
    let _ = rig.ui.map_command(BACK, &mut rig.editor);
    assert_eq!(rig.editor.active_tab_id(), rig.editor.tab_order()[0]);
}

#[test]
fn closing_the_tab_of_the_map_closes_the_reading() {
    let mut rig = rig();
    rig.editor.close_tab().unwrap();
    let _ = rig.ui.sync_maps(&mut rig.editor);
    assert_eq!(rig.ui.reviews.store().sessions(), []);
    assert!(rig.ui.reviews.readings.open.is_empty());
    assert_eq!(rig.ui.reviews.readings.closed.len(), 1);
}

/// It arrives while the user works on something else.
#[test]
fn it_waits_in_its_tab_when_the_user_went_on() {
    let mut rig = rig();
    let _ = rig.command(QUIT, "");
    let here = rig.editor.active_tab_id();
    let told = rig.ui.read_pull(code(), false, &mut rig.editor);
    assert_eq!(told.as_deref(), Some("#426 is ready in another tab"));
    assert_eq!(rig.editor.active_tab_id(), here);
    assert_eq!(rig.editor.tab_order().len(), 2);
}

/// The names of plugins can't hold the colon of Ruvi's own maps, so none can
/// open, update or close one.
#[test]
fn the_review_belongs_to_no_plugin() {
    let rig = rig();
    assert_eq!(rig.review().plugin, HOST_OWNER);
    assert!(HOST_OWNER.contains(':'));
}

#[test]
fn the_notes_say_what_they_are_about() {
    let mut end = an_end();
    assert_eq!(
        end.text(),
        "Notes on https://github.com/o/r/pull/426 at 0123456:\n\n\
         - `src/a.rs:1`: say why\n\nNot read yet: 1 file.\n"
    );
    end.tally.pending = 0;
    assert!(end.text().ends_with("say why\n"));
}

#[test]
fn a_reason_for_a_whole_file_is_one_note() {
    let mut rig = rig();
    let id = rig.review().id;
    let session = rig.ui.reviews.store.get_mut(id).unwrap();
    let changed = &mut session.files[1];
    assert_eq!(changed.hunks.len(), 2);
    for hunk in &mut changed.hunks {
        hunk.decision = HunkDecision::Rejected;
        let key = (hunk.diff.old_start, hunk.diff.old_count);
        changed.reasons.insert(key, "no".to_owned());
    }
    let notes = notes_of("src/a.rs", &session.files[1]);
    assert_eq!(notes, [("src/a.rs:1".to_owned(), "no".to_owned())]);
}

/// Git knows only the commits. The title comes with the list.
#[test]
fn a_title_from_github_names_the_map_instead_of_the_first_commit() {
    let mut rig = rig();
    let text = PullRequestText::new("Show \u{202e}hints", "Why");
    let listed = PullRequestCode {
        number: 427,
        text: Some(text),
        ..code()
    };
    assert_eq!(rig.open(listed), None);
    let flows = rig.ui.flows.sessions();
    let titles = flows.iter().map(|flow| flow.title.as_str());
    let titles: Vec<_> = titles.collect();
    assert_eq!(titles[0], "GitHub #426: Do it");
    assert!(titles[1].starts_with("GitHub #427: Show "), "{titles:?}");
    assert!(!titles[1].contains('\u{202e}'), "{titles:?}");
}
