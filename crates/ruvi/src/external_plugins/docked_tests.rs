//! Transcript buffers and docked inputs (decision 0022): who may stream
//! where, and the life of an input from open to submit and close.

use crate::external_plugins::roots::Root;
use std::collections::BTreeSet;
use std::path::Path;

use ruvi_core::editor::{EditorState, TabId};
use ruvi_core::plugin_api::Capability;
use ruvi_core::tab_context::TabContextMap;
use ruvi_modal::{KeyCode, KeyModifiers, KeyPress};
use ruvi_protocols::plugin::{
    InputRef, PERMISSION_DENIED, Position, Span, StreamOpenParams, StreamWriteParams, Style,
    TabOpenParams, UiInputOpenParams, UiInputStatusParams, methods,
};
use serde_json::json;

use super::Docked;
use crate::external_plugins::stream::Streams;
use crate::external_plugins::tabs::{self, TabOpenScope};

pub(in crate::external_plugins) const PLUGIN: &str = "harness";

pub(in crate::external_plugins) struct Rig {
    pub(in crate::external_plugins) editor: EditorState,
    tabs: TabContextMap,
    pub(in crate::external_plugins) docked: Docked,
    pub(in crate::external_plugins) tab: TabId,
}

pub(in crate::external_plugins) fn rig(root: &Path) -> Rig {
    let mut editor = EditorState::new();
    let mut tabs = TabContextMap::default();
    let scope = TabOpenScope {
        plugin: PLUGIN,
        project_root: &Root::resolve(root),
        plugin_data_dir: &Root::resolve(root),
        can_access_worktrees: false,
    };
    let params = TabOpenParams {
        root: root.to_string_lossy().into_owned(),
        title: None,
        focus: true,
        transcript: true,
        chat: false,
        home: false,
        at_start: false,
    };
    let opened = tabs::open(&mut editor, &mut tabs, scope, &params).unwrap();
    let tab = TabId(opened.tab.0);
    let mut docked = Docked::default();
    assert!(docked.add_transcript(&mut editor, tab, PLUGIN).is_some());
    Rig {
        editor,
        tabs,
        docked,
        tab,
    }
}

fn caps(list: &[Capability]) -> BTreeSet<Capability> {
    list.iter().copied().collect()
}

fn running(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|n| (*n).to_owned()).collect()
}

fn key(code: KeyCode) -> KeyPress {
    KeyPress::new(code, KeyModifiers::default())
}

pub(in crate::external_plugins) fn open_input(rig: &mut Rig) -> InputRef {
    let params = UiInputOpenParams {
        images: false,
        tab: ruvi_protocols::plugin::TabRef(rig.tab.0),
        prompt: Some("> ".into()),
        placeholder: Some("Ask\nanything".into()),
        keys: Vec::new(),
    };
    rig.docked.open(PLUGIN, params, &rig.tabs).unwrap().input
}

fn type_text(rig: &mut Rig, text: &str) {
    for ch in text.chars() {
        assert!(rig.docked.key(
            key(KeyCode::Char(ch)),
            &mut rig.editor,
            true,
            &mut Vec::new()
        ));
    }
}

/// The transcript is a scratch buffer only its plugin may stream into, with
/// `ui` alone; `ui` alone reaches no other buffer, and no other plugin
/// reaches the transcript, not even with `editor-write`.
#[test]
fn only_the_owner_streams_into_its_transcript() {
    let dir = tempfile::tempdir().unwrap();
    let mut rig = rig(dir.path());
    let transcript = rig.editor.active_buffer_id();
    assert!(rig.editor.is_scratch(transcript));
    assert!(!rig.editor.listed_buffer_ids().any(|b| b == transcript));
    let other = rig.editor.open_text("mine", None);
    let ui = caps(&[Capability::Ui]);
    let write = caps(&[Capability::EditorWrite]);

    assert!(
        rig.docked
            .may_stream(&rig.editor, PLUGIN, transcript, &ui)
            .is_ok()
    );
    let denied = |r: Result<(), _>| r.map_err(|e: ruvi_protocols::jsonrpc::ResponseError| e.code);
    let e = &rig.editor;
    assert_eq!(
        denied(rig.docked.may_stream(e, PLUGIN, other, &ui)),
        Err(PERMISSION_DENIED)
    );
    assert_eq!(
        denied(rig.docked.may_stream(e, "spy", transcript, &write)),
        Err(PERMISSION_DENIED)
    );
    assert!(rig.docked.may_stream(e, "spy", other, &write).is_ok());
    rig.editor.set_draft(other);
    assert_eq!(
        denied(rig.docked.may_stream(&rig.editor, "spy", other, &write)),
        Err(PERMISSION_DENIED)
    );

    // The stream lands although the user cannot edit the buffer, and the
    // buffer stays clean so `:q` never asks to save it.
    let mut streams = Streams::default();
    let at = Position { line: 0, col: 0 };
    let params = StreamOpenParams {
        buffer: ruvi_protocols::plugin::BufferRef(transcript.0),
        at,
    };
    let stream = streams
        .open(&mut rig.editor, PLUGIN, params)
        .unwrap()
        .stream;
    let text = StreamWriteParams {
        stream,
        text: "Hello".into(),
    };
    streams.write(PLUGIN, &text).unwrap();
    let _ = streams.flush(&mut rig.editor);
    let buffer = rig.editor.buffer(transcript).unwrap();
    assert_eq!(buffer.rope().to_string(), "Hello");
    assert!(!buffer.is_dirty());
}

/// Closing the tab deletes the transcript; a stopped plugin loses it.
#[test]
fn the_transcript_goes_with_its_tab() {
    let dir = tempfile::tempdir().unwrap();
    let mut rig = rig(dir.path());
    let transcript = rig.editor.active_buffer_id();
    assert!(!rig.docked.retain(&mut rig.editor, &running(&[PLUGIN])));
    assert!(rig.docked.retain(&mut rig.editor, &running(&[])) || rig.docked.owners().count() == 0);
    let ui = caps(&[Capability::Ui]);
    assert!(
        rig.docked
            .may_stream(&rig.editor, PLUGIN, transcript, &ui)
            .is_err()
    );
    rig.editor.close_tab().unwrap();
    assert!(rig.docked.retain(&mut rig.editor, &running(&[])));
    assert!(rig.editor.buffer(transcript).is_none());
}

/// An input needs a tab the plugin opened, and a tab holds one input.
#[test]
fn an_input_needs_an_own_tab_and_is_one_per_tab() {
    let dir = tempfile::tempdir().unwrap();
    let mut rig = rig(dir.path());
    let params = |tab: u64| UiInputOpenParams {
        images: false,
        tab: ruvi_protocols::plugin::TabRef(tab),
        prompt: None,
        placeholder: None,
        keys: Vec::new(),
    };
    let err = rig
        .docked
        .open("spy", params(rig.tab.0), &rig.tabs)
        .unwrap_err();
    assert_eq!(err.code, PERMISSION_DENIED);
    let first = rig
        .editor
        .tabs()
        .keys()
        .copied()
        .find(|t| *t != rig.tab)
        .unwrap();
    let err = rig
        .docked
        .open(PLUGIN, params(first.0), &rig.tabs)
        .unwrap_err();
    assert_eq!(err.code, PERMISSION_DENIED, "the user's own tab");
    let _ = open_input(&mut rig);
    assert!(
        rig.docked
            .open(PLUGIN, params(rig.tab.0), &rig.tabs)
            .is_err()
    );
}

/// `<CR>` sends the text and keeps an empty box open, `<C-j>` adds a line,
/// `<Esc>` hands keys to the transcript and `i` there comes back.
#[test]
fn submit_newline_leave_and_come_back() {
    let dir = tempfile::tempdir().unwrap();
    let mut rig = rig(dir.path());
    let input = open_input(&mut rig);
    type_text(&mut rig, "hi");
    let ctrl_j = KeyPress::new(KeyCode::Char('j'), KeyModifiers::CTRL);
    assert!(
        rig.docked
            .key(ctrl_j, &mut rig.editor, true, &mut Vec::new())
    );
    type_text(&mut rig, "you");
    assert!(
        rig.docked
            .key(key(KeyCode::Enter), &mut rig.editor, true, &mut Vec::new())
    );
    let sent = rig.docked.take_outgoing();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].method, methods::UI_INPUT_SUBMIT);
    assert_eq!(
        sent[0].params,
        json!({ "input": input.0, "text": "hi\nyou" })
    );
    assert_eq!(rig.docked.inputs[&rig.tab].text.text(), "");

    assert!(
        rig.docked
            .key(key(KeyCode::Esc), &mut rig.editor, true, &mut Vec::new())
    );
    assert!(!rig.docked.key(
        key(KeyCode::Char('j')),
        &mut rig.editor,
        true,
        &mut Vec::new()
    ));
    assert!(
        !rig.docked.key(
            key(KeyCode::Char('i')),
            &mut rig.editor,
            false,
            &mut Vec::new()
        ),
        "keys pending"
    );
    assert!(rig.docked.key(
        key(KeyCode::Char('i')),
        &mut rig.editor,
        true,
        &mut Vec::new()
    ));
    assert!(rig.docked.inputs[&rig.tab].focused);
    // `<Up>` recalls the sent entry.
    assert!(
        rig.docked
            .key(key(KeyCode::Up), &mut rig.editor, true, &mut Vec::new())
    );
    assert_eq!(rig.docked.inputs[&rig.tab].text.text(), "hi\nyou");
}

/// `i` in another buffer of the tab is the editor's, not the box's.
#[test]
fn refocus_only_from_the_transcript() {
    let dir = tempfile::tempdir().unwrap();
    let mut rig = rig(dir.path());
    let _ = open_input(&mut rig);
    assert!(
        rig.docked
            .key(key(KeyCode::Esc), &mut rig.editor, true, &mut Vec::new())
    );
    let _ = rig.editor.open_text("file", None);
    assert!(!rig.docked.key(
        key(KeyCode::Char('i')),
        &mut rig.editor,
        true,
        &mut Vec::new()
    ));
}

/// The box grows with its text, the plugin closes it (another plugin
/// cannot), and closing the tab or stopping the plugin sends
/// `ui/input/closed`.
#[test]
fn rows_close_and_closed_notifications() {
    let dir = tempfile::tempdir().unwrap();
    let mut rig = rig(dir.path());
    let input = open_input(&mut rig);
    assert!(rig.docked.sync_rows(&mut rig.editor));
    assert_eq!(rig.editor.tab_dock_rows(rig.tab), 1);
    type_text(&mut rig, &"x".repeat(200));
    assert!(rig.editor.tab_dock_rows(rig.tab) > 1);
    assert!(rig.docked.close(&mut rig.editor, "spy", input).is_err());
    rig.docked.close(&mut rig.editor, PLUGIN, input).unwrap();
    assert_eq!(rig.editor.tab_dock_rows(rig.tab), 0);
    assert!(
        rig.docked.take_outgoing().is_empty(),
        "the plugin closed it"
    );

    let input = open_input(&mut rig);
    assert!(rig.docked.retain(&mut rig.editor, &running(&[])));
    let closed = rig.docked.take_outgoing();
    assert_eq!(closed[0].method, methods::UI_INPUT_CLOSED);
    assert_eq!(closed[0].params, json!({ "input": input.0 }));
}

/// The status is the plugin's own to set, and the last one stays.
#[test]
fn only_the_owner_sets_the_status() {
    let dir = tempfile::tempdir().unwrap();
    let mut rig = rig(dir.path());
    let input = open_input(&mut rig);
    let says = |text: &str| UiInputStatusParams {
        input,
        status: vec![Span {
            text: text.into(),
            style: Style::Warn,
            bg: None,
        }],
    };
    rig.docked.set_status(PLUGIN, says("Plan")).unwrap();
    assert!(rig.docked.set_status("spy", says("Build")).is_err());
    assert_eq!(rig.docked.inputs[&rig.tab].status[0].text, "Plan");
}

/// A box that asked for images takes the pasted one and a named file, and
/// sends both; deleting nothing else changes the text.
#[test]
fn a_box_with_images_sends_what_was_pasted() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("copied");
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    png.extend_from_slice(&[0, 0, 0, 2, 0, 0, 0, 3]);
    std::fs::write(&source, png).unwrap();
    let mut rig = rig(dir.path());
    rig.docked.image_options.paste = vec!["cat".into(), source.display().to_string()];
    let params = UiInputOpenParams {
        images: true,
        tab: ruvi_protocols::plugin::TabRef(rig.tab.0),
        prompt: None,
        placeholder: None,
        keys: Vec::new(),
    };
    rig.docked.open(PLUGIN, params, &rig.tabs).unwrap();
    let paste = KeyPress::new(KeyCode::Char('v'), KeyModifiers::CTRL);
    for press in [paste, key(KeyCode::Enter)] {
        assert!(
            rig.docked
                .key(press, &mut rig.editor, true, &mut Vec::new())
        );
    }
    let sent = rig.docked.take_outgoing().pop().unwrap().params;
    assert_eq!(sent["text"], "[image 1]");
    assert!(
        sent["images"][0]
            .as_str()
            .unwrap()
            .ends_with("pasted-1.png")
    );
    assert_eq!(rig.docked.notice, None);
}

#[test]
fn pasting_a_ninth_image_sets_warning_notice_without_inserting_token() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("copied");
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    png.extend_from_slice(&[0, 0, 0, 2, 0, 0, 0, 3]);
    std::fs::write(&source, png).unwrap();
    let mut rig = rig(dir.path());
    rig.docked.image_options.paste = vec!["cat".into(), source.display().to_string()];
    let params = UiInputOpenParams {
        images: true,
        tab: ruvi_protocols::plugin::TabRef(rig.tab.0),
        prompt: None,
        placeholder: None,
        keys: Vec::new(),
    };
    rig.docked.open(PLUGIN, params, &rig.tabs).unwrap();
    let paste = KeyPress::new(KeyCode::Char('v'), KeyModifiers::CTRL);
    for _ in 0..crate::images::attach::MAX_IMAGES {
        assert!(
            rig.docked
                .key(paste, &mut rig.editor, true, &mut Vec::new())
        );
    }
    assert_eq!(rig.docked.notice, None);

    // The 9th paste must be rejected before inserting `[image 9]`.
    assert!(
        rig.docked
            .key(paste, &mut rig.editor, true, &mut Vec::new())
    );
    let text = rig.docked.inputs[&rig.tab].text.text();
    assert!(!text.contains("[image 9]"), "unexpected token in: {text}");
    assert!(text.contains("[image 8]"));
    let notice = rig.docked.notice.as_deref().unwrap_or("");
    assert!(notice.contains("WARN"), "expected warning notice: {notice}");
    assert!(notice.contains('8'), "expected limit in notice: {notice}");
}
