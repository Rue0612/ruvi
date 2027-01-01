//! Tests of answering a review from its map: what a yes needs, where it goes
//! next, and how the review ends.

use std::time::Duration;

use ruvi_core::coords::{BufferRow, ByteIdx};
use ruvi_core::disk_base::DiskBase;
use ruvi_core::flow::FlowMark;
use ruvi_core::layout::Rect;
use ruvi_core::review::{ReviewFile, ReviewSession};
use ruvi_core::tx::{ChangeSet, Edit, Transaction, TxOrigin};
use ruvi_protocols::plugin::{UiFlowOpenParams, methods};
use serde_json::{Value, json};

use super::super::map_actions::{ENTER, NEXT_NODE, NOTHING_TO_EDIT, TOGGLE_MAP};
use super::super::review_actions::{ACCEPT_FILE, Tally};
use super::*;

const COLS: u16 = 60;
const ROWS: u16 = 12;
/// Lines of the long change: more than a window.
const LONG: usize = 30;

struct Rig {
    dir: tempfile::TempDir,
    ui: PluginUi,
    editor: EditorState,
    review: u64,
    now: Instant,
}

/// A review of one file in its map, on the map's first box.
fn rig(before: &str, after: &str, nodes: &[Value]) -> Rig {
    rig_of(before, Some(after), nodes)
}

/// The same, where the file goes when there is no text `after`.
fn rig_of(before: &str, after: Option<&str>, nodes: &[Value]) -> Rig {
    let mut editor = EditorState::new();
    editor.open_text("mine\n", None);
    let mut ui = PluginUi::default();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("main.rs");
    std::fs::write(&path, before).unwrap();
    let on_disk = ruvi_core::io::load_file(&path).unwrap();
    let file = if let Some(after) = after {
        let mut file = ReviewFile::from_texts(path, None, None, before, after);
        file.disk = Some(DiskBase::of(&on_disk));
        file
    } else {
        ReviewFile::deletion_of(path, &on_disk)
    };
    let review = ui.reviews.store.insert(ReviewSession {
        plugin: "agent".to_owned(),
        files: vec![file],
        ..ReviewSession::default()
    });
    ui.reviews.open_view(&mut editor, review);
    let _ = editor.switch_tab(editor.tab_order()[0]);
    let mut all = vec![json!({ "id": "summary", "title": "Walkthrough", "body": "" })];
    all.extend(nodes.iter().cloned());
    let params: UiFlowOpenParams =
        serde_json::from_value(json!({ "mode": "map", "nodes": all })).unwrap();
    ui.flows.handle_open("agent", params).unwrap();
    let _ = ui.sync_maps(&mut editor);
    let params = serde_json::from_value(json!({ "review": review })).unwrap();
    ui.focus_review("agent", &params, &mut editor).unwrap();
    editor.set_viewport(COLS, ROWS);
    let now = Instant::now();
    Rig {
        dir,
        ui,
        editor,
        review,
        now,
    }
}

fn node(id: &str, first: usize, last: usize) -> Value {
    json!({ "id": id, "title": id, "body": "Why.", "target": {
        "kind": "review", "review": 1, "file": "main.rs",
        "line": first, "endLine": last } })
}

impl Rig {
    fn key(&mut self, id: &str) -> ReviewCommand {
        self.ui.review_command(id, "", &mut self.editor)
    }

    /// A frame drew the screen, long enough ago for a yes.
    fn read(&mut self) {
        let long_ago = self.now.checked_sub(Duration::from_secs(5)).unwrap();
        self.ui.note_code_shown(&self.editor, long_ago);
    }

    fn node(&self) -> Option<&str> {
        let code = self.ui.maps.code_in(self.editor.active_tab_id())?;
        Some(&code.node)
    }

    fn decisions(&self) -> Vec<HunkDecision> {
        let review = &self.ui.reviews.store().sessions()[0];
        review.files[0].hunks.iter().map(|h| h.decision).collect()
    }
}

fn told(text: &str) -> ReviewCommand {
    ReviewCommand::Done(Some(text.to_owned()))
}

fn two_changes() -> Rig {
    let nodes = [node("one", 0, 0), node("two", 2, 2)];
    rig("a\nb\nc\n", "A\nb\nC\n", &nodes)
}

/// `<CR>` on the first box starts, `y` goes on to the next node, and after
/// the last one Ruvi asks before it applies anything.
#[test]
fn a_yes_goes_to_the_next_change_and_then_asks_to_apply() {
    let mut rig = two_changes();
    assert_eq!(rig.key(ACCEPT_HUNK), told(SHOW_CODE_FIRST));
    let _ = rig.ui.map_command(ENTER, &mut rig.editor);
    assert_eq!(rig.node(), Some("one"));
    rig.read();
    assert_eq!(rig.key(ACCEPT_HUNK), ReviewCommand::Done(None));
    assert_eq!(rig.node(), Some("two"));
    assert_eq!(
        rig.decisions(),
        [HunkDecision::Accepted, HunkDecision::Pending]
    );
    rig.read();
    let ReviewCommand::ConfirmFinish {
        review, answers, ..
    } = rig.key(ACCEPT_HUNK)
    else {
        panic!("no question");
    };
    let all = Tally {
        accepted: 2,
        ..Tally::default()
    };
    assert_eq!(answers, Some(all));
    assert_eq!(
        rig.ui.reviews.store().sessions().len(),
        1,
        "nothing applied"
    );
    let home = rig.editor.tab_order()[0];
    assert_eq!(rig.ui.confirm_finish(review, &mut rig.editor), None);
    assert_eq!(rig.editor.active_tab_id(), home);
    let saved = std::fs::read_to_string(rig.dir.path().join("main.rs")).unwrap();
    assert_eq!(saved, "A\nb\nC\n");
}

/// The map shows each answer as soon as it is given.
#[test]
fn the_map_marks_what_was_answered() {
    let mut rig = two_changes();
    let _ = rig.ui.map_command(ENTER, &mut rig.editor);
    rig.read();
    assert_eq!(rig.key(ACCEPT_HUNK), ReviewCommand::Done(None));
    assert!(rig.ui.sync_maps(&mut rig.editor), "drawn again");
    assert!(!rig.ui.sync_maps(&mut rig.editor), "once");
    let flow = &rig.ui.flows.sessions()[0];
    let sizes = super::super::map_tab::sizes(&rig.editor);
    let map = rig.ui.maps.tabs[0].view.layout(flow, sizes);
    let mark = |id: &str| map.find(id).unwrap().mark.as_ref().map(|m| m.mark);
    assert_eq!(mark("one"), Some(FlowMark::Accepted));
    assert_eq!(mark("two"), None);
}

/// A yes to code that no frame drew, or that only just came up, accepts
/// nothing.
#[test]
fn a_yes_needs_the_code_on_the_screen_for_a_while() {
    let mut rig = two_changes();
    let _ = rig.ui.map_command(ENTER, &mut rig.editor);
    assert_eq!(rig.key(ACCEPT_HUNK), told(MORE_TO_READ));
    rig.ui.note_code_shown(&rig.editor, Instant::now());
    assert_eq!(rig.key(ACCEPT_HUNK), told(JUST_SHOWN));
    assert_eq!(rig.decisions(), [HunkDecision::Pending; 2]);
}

fn long(prefix: &str) -> String {
    (0..LONG).map(|i| format!("{prefix} {i}\n")).collect()
}

/// Presses `y` until the change is accepted, drawing a frame before each.
fn presses(rig: &mut Rig) -> usize {
    for pressed in 1..=LONG {
        rig.read();
        if rig.key(ACCEPT_HUNK) != told(MORE_TO_READ) {
            return pressed;
        }
        assert_eq!(rig.decisions(), [HunkDecision::Pending]);
    }
    panic!("never accepted");
}

/// A change longer than the window is read page by page: `y` shows the next
/// rows and accepts only at the end. Deleted rows count too, although no
/// cursor can be on them.
#[test]
fn a_long_change_is_read_to_its_end_before_a_yes_counts() {
    let nodes = [node("one", 0, LONG)];
    let mut added = rig("x\n", &format!("{}x\n", long("new")), &nodes);
    let _ = added.ui.map_command(ENTER, &mut added.editor);
    assert!(presses(&mut added) > LONG / usize::from(ROWS));
    let mut deleted = rig(&format!("{}x\n", long("old")), "x\n", &nodes);
    let _ = deleted.ui.map_command(ENTER, &mut deleted.editor);
    assert!(presses(&mut deleted) > LONG / usize::from(ROWS));
}

/// Rows that were read are left out of their own change only: an edit can
/// put another change in its place, which shows from its first row.
#[test]
fn rows_already_read_are_not_left_out_of_another_change() {
    let before = format!("top\nkeep\n{}x\n", long("old"));
    let mut rig = rig(&before, "top\nkeep\nx\n", &[node("one", 0, LONG)]);
    let _ = rig.ui.map_command(ENTER, &mut rig.editor);
    rig.read();
    assert_eq!(rig.key(ACCEPT_HUNK), told(MORE_TO_READ));
    let passed = |rig: &Rig| rig.ui.maps.tabs[0].code.as_ref().unwrap().passed;
    assert!(passed(&rig).is_some_and(|(hunk, rows)| hunk == 0 && rows > 0));

    let _ = rig.ui.map_command(TOGGLE_MAP, &mut rig.editor);
    assert!(passed(&rig).is_some(), "the same change");
    let top = Edit::new(ByteIdx(0), ByteIdx("top\n".len()), "");
    let changes = ChangeSet::single(top, rig.editor.active_buffer().rope()).unwrap();
    let tx = Transaction::new(changes, None, None, None, TxOrigin::User);
    rig.editor.commit_active(tx).unwrap();
    let _ = rig.ui.sync_reviews(&mut rig.editor);
    let _ = rig.ui.sync_maps(&mut rig.editor);
    assert_eq!(rig.decisions().len(), 2);
    assert_eq!(passed(&rig), None);
}

/// Two nodes of one hunk: it is accepted once both said yes.
#[test]
fn a_shared_hunk_waits_for_every_node() {
    let nodes = [node("one", 0, 1), node("two", 3, 4)];
    let mut rig = rig("", "a\nb\n\nc\nd\n", &nodes);
    let _ = rig.ui.map_command(ENTER, &mut rig.editor);
    rig.read();
    assert_eq!(rig.key(ACCEPT_HUNK), ReviewCommand::Done(None));
    assert_eq!(rig.decisions(), [HunkDecision::Pending]);
    assert_eq!(rig.node(), Some("two"));
    rig.read();
    let last = rig.key(ACCEPT_HUNK);
    assert!(
        matches!(last, ReviewCommand::ConfirmFinish { .. }),
        "{last:?}"
    );
    assert_eq!(rig.decisions(), [HunkDecision::Accepted]);
}

/// The note sits above its node's own change, not the file's first one.
#[test]
fn the_note_is_above_the_nodes_own_lines() {
    let mut rig = two_changes();
    let _ = rig.ui.map_command(ENTER, &mut rig.editor);
    assert!(rig.ui.show_node("two", &mut rig.editor));
    let win = rig.editor.active_window_id();
    let lines = rig.editor.window_virtual_lines(win).unwrap();
    assert!(lines.before[&BufferRow(2)].iter().any(|l| l.text == "two"));
    assert!(lines.before[&BufferRow(0)].iter().all(|l| l.text != "two"));
    assert_eq!(rig.editor.cursor_row_byte_col().0, BufferRow(2));
}

/// A node opens at a change that says something, not at its imports, and a
/// yes still waits until those showed too.
#[test]
fn a_node_opens_after_its_imports() {
    let many = "same\n".repeat(LONG);
    let after = format!("use b;\n{many}new\n");
    let whole = json!({ "id": "all", "title": "all", "body": "",
        "target": { "kind": "review", "review": 1, "file": "main.rs" } });
    let mut rig = rig(&many, &after, &[whole]);
    let _ = rig.ui.map_command(ENTER, &mut rig.editor);
    assert_eq!(rig.editor.cursor_row_byte_col().0, BufferRow(LONG + 1));
    rig.read();
    assert_eq!(
        rig.key(ACCEPT_HUNK),
        ReviewCommand::Done(Some(MORE_TO_READ.to_owned()))
    );
    assert_eq!(rig.editor.cursor_row_byte_col().0, BufferRow(0));
    rig.read();
    let last = rig.key(ACCEPT_HUNK);
    assert!(
        matches!(last, ReviewCommand::ConfirmFinish { .. }),
        "{last:?}"
    );
}

/// `n` asks for a reason, and a rejection without one rejects nothing.
#[test]
fn a_no_needs_a_reason() {
    let mut rig = two_changes();
    let _ = rig.ui.map_command(ENTER, &mut rig.editor);
    assert!(matches!(
        rig.key(REJECT_HUNK),
        ReviewCommand::AskReason { .. }
    ));
    assert_eq!(rig.key(REJECT_HUNK_BECAUSE), told(NEEDS_REASON));
    let because = (REJECT_HUNK_BECAUSE, "too slow");
    let _ = rig.ui.review_command(because.0, because.1, &mut rig.editor);
    assert_eq!(rig.decisions()[0], HunkDecision::Rejected);
    assert_eq!(rig.node(), Some("two"));
    assert_eq!(rig.key(ACCEPT_FILE), told(ONLY_IN_REVIEW_TAB));
}

/// The map goes with its review, back to where the user opened it from.
#[test]
fn the_map_closes_with_its_review() {
    let mut rig = two_changes();
    let home = rig.editor.tab_order()[0];
    let _ = rig.key(QUIT);
    let _ = rig.ui.sync_maps(&mut rig.editor);
    assert_eq!(rig.editor.active_tab_id(), home);
    assert_eq!(rig.editor.tab_order(), [home]);
    assert_eq!(rig.ui.flows.sessions().len(), 0);
    let notices = rig.ui.take_notices();
    let resolved = notices
        .iter()
        .find(|n| n.method == methods::REVIEW_RESOLVED);
    let params = &resolved.unwrap().params;
    assert_eq!(params["review"], rig.review);
    assert_eq!(params["decision"], "rejected");
}

/// The bar under the map names what is selected, counts the answers and says
/// what `<CR>` does.
#[test]
fn the_bar_under_the_map_says_how_to_start() {
    let mut rig = two_changes();
    let _ = rig.ui.sync_maps(&mut rig.editor);
    let bar = |rig: &mut Rig| {
        let area = Rect {
            row: 0,
            col: 0,
            width: 80,
            height: ROWS,
        };
        rig.editor.set_last_layout_area(area);
        rig.ui.maps.card_keys.enter = "<CR>".to_owned();
        let mut grid = CellGrid::new(80, ROWS + 1);
        let theme = UiTheme::default();
        let maps = &rig.ui.maps;
        maps.render(
            &rig.ui.flows,
            &rig.ui.reviews,
            &rig.editor,
            &mut grid,
            &theme,
        );
        grid.row_text(ROWS).trim().to_owned()
    };
    assert_eq!(
        bar(&mut rig),
        "Map: Walkthrough │ ✓0 ✗0 ·2 │ <CR> start the review"
    );
    let _ = rig.ui.map_command(NEXT_NODE, &mut rig.editor);
    assert_eq!(bar(&mut rig), "Map: one │ ✓0 ✗0 ·2 │ <CR> open");
}

/// What the map leaves out is shown at its own change, not at one that
/// another node already asked about.
#[test]
fn a_node_of_the_rest_starts_at_what_it_asks_about() {
    let mut rig = rig("a\nb\nc\n", "A\nb\nC\n", &[node("one", 0, 0)]);
    let _ = rig.ui.sync_maps(&mut rig.editor);
    let _ = rig.ui.map_command(ENTER, &mut rig.editor);
    rig.read();
    assert_eq!(rig.key(ACCEPT_HUNK), ReviewCommand::Done(None));
    assert_eq!(rig.node(), Some("ruvi:0"));
    assert_eq!(rig.editor.cursor_row_byte_col().0, BufferRow(2));
}

/// The code of a file that goes is its old text, which has to be read to its
/// end like any other change; `y` and `n` answer it, nothing edits it, and
/// the question at the end names it.
#[test]
fn a_deleted_file_is_read_and_answered_like_a_change() {
    let old = long("old");
    let whole = json!({ "id": "gone", "title": "gone", "body": "Why.", "target": {
        "kind": "review", "review": 1, "file": "main.rs" } });
    let left_out = json!({ "id": "turn", "title": "turn", "body": "", "target": {
        "kind": "review", "review": 1 } });
    for node in [whole, left_out] {
        let mut rig = rig_of(&old, None, &[node]);
        let _ = rig.ui.map_command(ENTER, &mut rig.editor);
        assert_eq!(rig.editor.active_buffer().rope().to_string(), old);
        let told = rig.ui.map_command(TOGGLE_MAP, &mut rig.editor);
        assert_eq!(told.as_deref(), Some(NOTHING_TO_EDIT));
        assert!(presses(&mut rig) > LONG / usize::from(ROWS));
        assert_eq!(rig.decisions(), [HunkDecision::Accepted]);
        assert!(rig.dir.path().join("main.rs").exists());
        let ReviewCommand::ConfirmFinish { going, .. } = rig.key(FINISH) else {
            panic!("no question");
        };
        assert_eq!(going.len(), 1);
        let _ = rig
            .ui
            .review_command(REJECT_HUNK_BECAUSE, "used", &mut rig.editor);
        assert_eq!(rig.decisions(), [HunkDecision::Rejected]);
    }
}

#[path = "map_told_tests.rs"]
mod told;
