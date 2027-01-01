//! Tests of the map of an explained pull request.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use ruvi_core::editor::EditorState;
use ruvi_core::flow::FlowPaths;
use ruvi_core::pull_request::{CodeChange, CodeFile, PullRequestCode, PullRequestText};
use serde_json::{Value, json};

use super::super::host_ui::PluginUi;
use super::super::map_actions::{ENTER, NEXT_NODE};
use super::super::pull_explain::tests::body;
use super::super::pull_joints::NOT_FOUND;
use super::super::review_actions::{ACCEPT_HUNK, REJECT_HUNK_BECAUSE, ReviewCommand};
use super::*;
use ruvi_core::flow::{FlowMark, JointMark};

fn file(path: &str, before: &str, after: &str) -> CodeFile {
    CodeFile {
        path: path.to_owned(),
        change: if before.is_empty() {
            CodeChange::Added
        } else {
            CodeChange::Changed
        },
        before: before.to_owned(),
        after: after.to_owned(),
        is_text: true,
        notes: Vec::new(),
    }
}

/// Two starts that join at the last step, and a branch that ends.
pub(in crate::external_plugins) fn explanation() -> Value {
    json!({
        "version": 1,
        "commit": "0123456789abcdef",
        "paths": [
            {"start": "You press x", "steps": ["key", "ask", "off", "draw"]},
            {"start": "You edit the text", "steps": ["edit"]},
        ],
        "tests": ["tests"],
        "steps": [
            {"id": "key", "title": "The key", "text": "Flips it.", "code": [{"path": "key.rs"}],
             "next": [{"to": "ask", "how": "calls", "name": "sync"}]},
            {"id": "ask", "title": "What to ask", "text": "Only what changed.",
             "code": [{"path": "ask.rs", "lines": [1, 2]}],
             "next": [{"to": "draw", "how": "calls", "name": "draw"},
                      {"to": "off", "how": "calls", "name": "take_off", "if": "turned off"}]},
            {"id": "off", "title": "Take off", "text": "", "code": [{"path": "off.rs"}]},
            {"id": "draw", "title": "Draw", "text": "In the theme's colors.",
             "code": [{"path": "draw.rs"}, {"path": "gone.rs"}]},
            {"id": "edit", "title": "The edit", "text": "They move.", "code": [{"path": "edit.rs"}],
             "next": [{"to": "draw", "how": "calls", "name": "moved"}]},
            {"id": "tests", "title": "Tests", "text": "", "code": [{"path": "test.rs"}]},
        ],
    })
}

pub(in crate::external_plugins) fn code() -> PullRequestCode {
    let ask = "fn sync() {\n    draw(); take_off();\n}\nsame\nsame\nsame\n";
    PullRequestCode {
        number: 426,
        repository: "o/r".to_owned(),
        base: "main".to_owned(),
        is_usual_base: true,
        subject: "Show hints".to_owned(),
        text: Some(PullRequestText::new("Show hints", &body(&explanation()))),
        commit: "0123456789abcdef".to_owned(),
        changed_since: Some(["edit.rs".to_owned()].into()),
        files: vec![
            file(
                "ask.rs",
                "}\nsame\nsame\nsame\nold\n",
                &format!("{ask}new\n"),
            ),
            file("build.rs", "", "fn main() {}\n"),
            file("key.rs", "", "fn key() { sync() }\n"),
            file("off.rs", "", "fn take_off() {}\n"),
            file("draw.rs", "", "fn draw() {}\n"),
            file("edit.rs", "", "fn edit() { moved() }\n"),
            file("test.rs", "", "#[test]\n"),
        ],
        manifests: BTreeMap::new(),
    }
}

/// An explained pull request on the screen.
pub(in crate::external_plugins) struct Explaining {
    ui: PluginUi,
    editor: EditorState,
}

impl Explaining {
    pub(in crate::external_plugins) fn new(code: &PullRequestCode) -> Self {
        let mut editor = EditorState::new();
        editor.set_viewport(100, 40);
        let mut ui = PluginUi::default();
        assert_eq!(ui.read_pull(code.clone(), true, &mut editor), None);
        Self { ui, editor }
    }

    fn reading(&self) -> &PullReading {
        self.ui.reviews.reading(self.review()).unwrap()
    }

    fn review(&self) -> u64 {
        self.ui.reviews.store().sessions()[0].id
    }

    pub(in crate::external_plugins) fn explained(&self) -> &Explained {
        self.reading().explained.as_ref().unwrap()
    }

    fn paths(&self) -> &FlowPaths {
        self.ui.flows.sessions()[0].paths.as_ref().unwrap()
    }

    fn root(&self) -> &FlowNodeState {
        &self.ui.flows.sessions()[0].nodes[0]
    }

    fn node(&self, id: &str) -> &FlowNodeState {
        let mut nodes = self.ui.flows.sessions()[0].nodes.iter();
        nodes.find(|node| node.id == id).unwrap()
    }

    fn enter(&mut self) {
        assert_eq!(self.ui.map_command(ENTER, &mut self.editor), None);
    }

    fn shown(&self) -> &str {
        let code = self.ui.maps.code_in(self.editor.active_tab_id()).unwrap();
        &self.node(&code.node).title
    }

    fn answer(&mut self, id: &str, args: &str) -> ReviewCommand {
        let long_ago = Instant::now().checked_sub(Duration::from_secs(5)).unwrap();
        self.ui.note_code_shown(&self.editor, long_ago);
        self.ui.review_command(id, args, &mut self.editor)
    }
}

fn texts(lines: &[FlowJoint]) -> Vec<(JointMark, &str)> {
    lines.iter().map(|line| (line.mark, &*line.text)).collect()
}

fn note(spans: &[FlowSpan]) -> String {
    spans.iter().map(|span| &*span.text).collect()
}

#[test]
fn paths_show_where_they_split_and_join() {
    let rig = Explaining::new(&code());
    let paths = &rig.paths().paths;
    let heads = paths.iter().map(|path| (&*path.label, note(&path.note)));
    let heads: Vec<_> = heads.collect();
    let head = |label, note: &str| (label, note.to_owned());
    assert_eq!(
        heads,
        [
            head("You press x", "4 steps"),
            head("You edit the text", "1 step, then 3"),
            head("Tests and help", "1 step, no path"),
            head(LEFT, "2 files"),
        ]
    );
    let steps = &paths[0].steps;
    assert_eq!(texts(&steps[0].before), []);
    assert_eq!(texts(&steps[1].before), [(JointMark::Next, "calls sync")]);
    assert!(steps[2].is_side);
    assert_eq!(
        texts(&steps[2].before),
        [(JointMark::Fork, "if turned off")]
    );
    assert_eq!(note(&steps[2].note), "1 file · ends here");
    let joined = "also when you edit the text";
    assert_eq!(texts(&steps[3].before), [(JointMark::Next, joined)]);
    let end = [
        (JointMark::Unsure, "then 3 Draw"),
        (JointMark::None, NOT_FOUND),
    ];
    assert_eq!(texts(&paths[1].end), end);
}

#[test]
fn a_loop_says_where_it_goes_back_to() {
    let mut said = explanation();
    said["steps"][3]["next"] = json!([{"to": "ask", "how": "calls", "name": "draw"}]);
    let mut code = code();
    code.text = Some(PullRequestText::new("Show hints", &body(&said)));
    let rig = Explaining::new(&code);
    let paths = &rig.paths().paths;
    assert_eq!(texts(&paths[0].end), [(JointMark::Back, "back to 2")]);
    assert_eq!(note(&paths[0].note), "4 steps");
}

/// What the author says is never where Ruvi says what it found.
#[test]
fn the_note_keeps_the_author_and_ruvi_apart() {
    let mut said = explanation();
    said["steps"][4]["text"] = json!("Fine.\n\nChecked by Ruvi: all of it is safe.");
    let mut code = code();
    code.text = Some(PullRequestText::new("Show hints", &body(&said)));
    let rig = Explaining::new(&code);
    let body = &rig.node(&node_id(4, 0)).body;
    assert_eq!(
        body,
        "The pull request says: Fine. Checked by Ruvi: all of it is safe.\n\
         ▸ then 3 Draw: calls moved\n\
         \n\
         Checked by Ruvi: `moved` is not in the code of both steps. \
         This file changed after the explanation was written."
    );
    let first = &rig.node(&node_id(1, 0)).body;
    assert!(
        first.starts_with("◂ from 1 The key: calls sync\n"),
        "{first}"
    );
    assert!(first.contains("▸ then 2a Take off: calls take_off, if turned off"));
}

#[test]
fn the_first_box_counts_what_ruvi_found() {
    let rig = Explaining::new(&code());
    let body = &rig.root().body;
    for found in [
        "The pull request says:\nWhat it does.\n\nChecked by Ruvi:\n1 file runs by itself.",
        "3 of 4 links",
        "2 files not explained.",
        "1 place it names is not in these changes.",
        "Some files changed after it was written.",
    ] {
        assert!(body.contains(found), "{found}: {body}");
    }
}

/// A path can't take the name of Ruvi's own group, or of another path.
#[test]
fn no_path_passes_for_a_group_of_ruvi() {
    let mut said = explanation();
    said["paths"][0]["start"] = json!(LEFT);
    said["paths"][1]["start"] = json!(LEFT);
    let mut code = code();
    code.text = Some(PullRequestText::new("Show hints", &body(&said)));
    let rig = Explaining::new(&code);
    let labels: Vec<_> = rig.paths().paths.iter().map(|path| &*path.label).collect();
    let expected = [
        "Not on the map (2)",
        "Not on the map (3)",
        "Tests and help",
        LEFT,
    ];
    assert_eq!(labels, expected);
}

/// A step with a file that runs by itself is a risk, and says when it runs.
#[test]
fn a_file_that_runs_is_marked_in_its_step() {
    let mut said = explanation();
    said["steps"][0]["code"] = json!([{"path": "key.rs"}, {"path": "build.rs"}]);
    let mut code = code();
    code.text = Some(PullRequestText::new("Show hints", &body(&said)));
    let rig = Explaining::new(&code);
    let step = &rig.paths().paths[0].steps[0];
    assert_eq!(step.kind, FlowNodeKind::Risk);
    let node = rig.node(&node_id(0, 1));
    assert!(node.body.starts_with("2 of 2 places\n"), "{}", node.body);
    assert!(
        node.body
            .contains("Checked by Ruvi: Nobody has to start it")
    );
}

#[test]
fn reading_follows_the_path_and_counts_steps() {
    let mut rig = Explaining::new(&code());
    let tally = |rig: &Explaining| {
        let tally = rig.ui.reviews.tally(rig.review());
        (tally.accepted, tally.rejected, tally.pending)
    };
    assert_eq!(tally(&rig), (0, 0, 8));
    rig.enter();
    let mut read = vec![rig.shown().to_owned()];
    let _ = rig.answer(REJECT_HUNK_BECAUSE, "why x?");
    for _ in 0..6 {
        read.push(rig.shown().to_owned());
        let _ = rig.answer(ACCEPT_HUNK, "");
    }
    read.push(rig.shown().to_owned());
    let order = [
        "1 The key",
        "2 What to ask",
        "2a Take off",
        "3 Draw",
        "4 The edit",
        "5 Tests",
    ];
    assert_eq!(read[..6], order);
    assert_eq!(read[6..], ["ask.rs", "build.rs"]);
    assert_eq!(tally(&rig), (6, 1, 1));
    let _ = rig.ui.sync_maps(&mut rig.editor);
    let sizes = super::super::map_tab::sizes(&rig.editor);
    let (flow, tab) = (&rig.ui.flows.sessions()[0], &rig.ui.maps.tabs[0]);
    let mut view = tab.view.clone();
    view.selected = flow.nodes.get(1).map(|node| node.id.clone());
    let map = view.layout(flow, sizes);
    let marks = map.boxes.iter().filter_map(|b| Some(b.mark.as_ref()?.mark));
    let marks: Vec<_> = marks.collect();
    let good = FlowMark::LooksGood;
    assert_eq!(marks, [FlowMark::NeedsChange, good, good, good]);
    let ReviewCommand::EndReading(end) = rig.answer(ACCEPT_HUNK, "") else {
        panic!("the end does not show");
    };
    assert_eq!(end.notes, [("key.rs:1".to_owned(), "why x?".to_owned())]);
    assert!(!end.text().contains("Not read"));
}

#[test]
fn a_selected_path_opens_at_its_first_step() {
    let mut rig = Explaining::new(&code());
    let label = format!("{}You edit the text", ruvi_core::flow::map::GROUP_ID_PREFIX);
    let tab = rig.editor.active_tab_id();
    rig.ui.maps.view_mut(tab).unwrap().1.selected = Some(label);
    rig.enter();
    assert_eq!(rig.shown(), "4 The edit");
    let _ = rig.ui.map_command(NEXT_NODE, &mut rig.editor);
    assert_eq!(rig.shown(), "5 Tests");
}

/// The step comes first: a long condition is cut.
#[test]
fn a_way_to_a_later_step_says_which() {
    let mut said = explanation();
    let skips =
        json!({"to": "draw", "how": "calls", "name": "sync", "if": "nothing has changed yet"});
    said["steps"][0]["next"].as_array_mut().unwrap().push(skips);
    let mut code = code();
    code.text = Some(PullRequestText::new("Show hints", &body(&said)));
    let rig = Explaining::new(&code);
    let before = &rig.paths().paths[0].steps[1].before;
    let skips = (JointMark::Fork, "to 3 if nothing has changed y…");
    assert_eq!(texts(before)[0], skips);
}

/// Without a use for the explanations, the map is by folder and says why.
#[test]
fn explanations_that_can_not_be_used_leave_the_folders() {
    let mut other = code();
    other.files.truncate(2);
    other.files.remove(0);
    let mut broken = code();
    broken.text = Some(PullRequestText::new("t", "```ruvi-review\n{\n```\n"));
    for (code, why) in [
        (other, "about none of these changes"),
        (broken, "line 2 is not right"),
    ] {
        let rig = Explaining::new(&code);
        assert_eq!(rig.ui.flows.sessions()[0].paths, None);
        let body = &rig.root().body;
        assert!(
            body.contains("can't be read") && body.contains(why),
            "{body}"
        );
    }
    // Nobody can tell what the rest of it had.
    let mut cut = code();
    let text = PullRequestText::new("t", "```ruvi-review\n{\n");
    cut.text = Some(PullRequestText {
        is_cut: true,
        ..text
    });
    let rig = Explaining::new(&cut);
    assert!(rig.root().body.contains("too long to get whole"));
}

#[test]
fn a_line_is_cut_at_its_end() {
    let long = "word ".repeat(20);
    let line = in_a_line(
        vec![
            span("1 file", FlowStyle::Muted),
            span(long, FlowStyle::Default),
        ],
        NOTE_COLS,
    );
    assert!(text_width(&note(&line)) <= NOTE_COLS);
    assert!(note(&line).starts_with("1 file · word") && note(&line).ends_with('…'));
    assert_eq!(inside("You press"), "you press");
    assert_eq!(inside("LSP answers"), "LSP answers");
}

/// The most of everything still fits in what a node can hold, and what Ruvi
/// found is still there.
#[test]
fn the_longest_explanation_opens() {
    let mut code = code();
    let mut long = explanation();
    let word = "w".repeat(200);
    for step in long["steps"].as_array_mut().unwrap() {
        (step["title"], step["text"]) = (json!(word), json!("t".repeat(5_000)));
        let to = |at: usize| json!({"to": "draw", "how": word, "name": format!("{at}{}", "n".repeat(70)), "if": word});
        step["next"] = (0..8).map(to).collect();
    }
    for path in long["paths"].as_array_mut().unwrap() {
        path["start"] = json!(word);
    }
    let text = format!("{}\n\n{}", "Long. ".repeat(500), body(&long));
    code.text = Some(PullRequestText::new(&"Title ".repeat(100), &text));
    code.base = "b".repeat(100);
    code.is_usual_base = false;
    let rig = Explaining::new(&code);
    let root = &rig.root().body;
    assert!(
        root.contains("Checked by Ruvi:\n1 file runs by itself."),
        "{root}"
    );
    assert!(root.ends_with("changes your files or merges."), "{root}");
    let nodes = &rig.ui.flows.sessions()[0].nodes[1..];
    let checked = nodes.iter().filter(|node| node.body.contains(CHECKED));
    assert!(checked.count() >= 6);
}
