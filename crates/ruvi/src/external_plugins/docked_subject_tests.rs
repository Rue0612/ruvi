use ruvi_core::text_input::TextInput;
use ruvi_modal::{KeyCode, KeyModifiers, KeyPress};
use ruvi_protocols::plugin::{InputRef, methods};
use serde_json::json;

use super::*;
use crate::external_plugins::docked::tests::{PLUGIN, Rig, open_input, rig};

fn goal() -> InputSubject {
    InputSubject {
        id: "goal-3".to_owned(),
        label: "GOAL".to_owned(),
        text: "Save big files faster".to_owned(),
        without: "talk about the whole project".to_owned(),
    }
}

fn set(rig: &mut Rig, input: InputRef, subject: Option<InputSubject>) -> Result<(), ResponseError> {
    let params = UiInputSubjectParams { input, subject };
    rig.docked.set_subject(&mut rig.editor, PLUGIN, params)
}

/// Sends `text` and returns the message as the plugin gets it.
fn send(rig: &mut Rig, text: &str) -> serde_json::Value {
    let keys = text.chars().map(KeyCode::Char).chain([KeyCode::Enter]);
    for code in keys {
        let key = KeyPress::new(code, KeyModifiers::NONE);
        assert!(rig.docked.key(key, &mut rig.editor, true, &mut Vec::new()));
    }
    let sent = rig.docked.take_outgoing().pop().unwrap();
    assert_eq!(sent.method, methods::UI_INPUT_SUBMIT);
    sent.params
}

#[test]
fn every_message_has_the_subject_that_was_over_the_box() {
    let dir = tempfile::tempdir().unwrap();
    let mut rig = rig(dir.path());
    let input = open_input(&mut rig);
    set(&mut rig, input, Some(goal())).unwrap();
    assert_eq!(rig.editor.tab_dock_rows(rig.tab), 2, "a row of its own");
    let with = json!({ "input": input.0, "text": "a", "subject": "goal-3" });
    assert_eq!(send(&mut rig, "a"), with);
    assert_eq!(send(&mut rig, "a"), with, "it stays");
    set(&mut rig, input, None).unwrap();
    assert_eq!(rig.editor.tab_dock_rows(rig.tab), 1);
    assert_eq!(
        send(&mut rig, "b"),
        json!({ "input": input.0, "text": "b" })
    );
}

#[test]
fn backspace_in_the_empty_box_drops_it() {
    for key in [
        KeyPress::new(KeyCode::Backspace, KeyModifiers::NONE),
        KeyPress::new(KeyCode::Char('h'), KeyModifiers::CTRL),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let mut rig = rig(dir.path());
        let input = open_input(&mut rig);
        set(&mut rig, input, Some(goal())).unwrap();
        assert_eq!(rig.editor.tab_dock_rows(rig.tab), 2);
        assert!(rig.docked.key(key, &mut rig.editor, true, &mut Vec::new()));
        assert_eq!(rig.editor.tab_dock_rows(rig.tab), 1);
        assert_eq!(
            send(&mut rig, "b"),
            json!({ "input": input.0, "text": "b" })
        );
    }
}

/// The user empties the box with the key held, and still means the goal.
#[test]
fn a_held_backspace_stops_at_the_subject() {
    let dir = tempfile::tempdir().unwrap();
    let mut rig = rig(dir.path());
    let input = open_input(&mut rig);
    set(&mut rig, input, Some(goal())).unwrap();
    let docked = rig.docked.inputs.get_mut(&rig.tab).unwrap();
    docked.text = TextInput::default();
    docked.text.insert("ab");
    let start = Instant::now();
    let held = Duration::from_millis(33);
    for repeat in 0..20 {
        docked.backspace(start + held * repeat);
        assert!(docked.subject.is_some(), "repeat {repeat}");
    }
    assert_eq!(docked.text.text(), "");
    docked.backspace(start + held * 20 + HELD_KEY_GAP);
    assert!(docked.subject.is_none(), "a new press");
}

#[test]
fn a_subject_is_checked_and_only_its_plugin_sets_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut rig = rig(dir.path());
    let input = open_input(&mut rig);
    let wrong: [fn(&mut InputSubject); 6] = [
        |s| s.id.clear(),
        |s| s.id = "x".repeat(MAX_ID + 1),
        |s| s.label = "x".repeat(MAX_LABEL + 1),
        |s| s.without = "x".repeat(MAX_WITHOUT + 1),
        |s| s.text.push('\n'),
        |s| s.label = "\u{1b}[2J".to_owned(),
    ];
    for change in wrong {
        let mut subject = goal();
        change(&mut subject);
        assert!(
            set(&mut rig, input, Some(subject.clone())).is_err(),
            "{subject:?}"
        );
    }
    let subject = Some(goal());
    let params = UiInputSubjectParams { input, subject };
    assert!(
        rig.docked
            .set_subject(&mut rig.editor, "spy", params)
            .is_err()
    );
    assert!(rig.docked.inputs[&rig.tab].subject.is_none());
}
