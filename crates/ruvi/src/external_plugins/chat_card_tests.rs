use std::sync::mpsc::{Receiver, channel};

use ruvi_core::editor::{MemoryClipboard, TabId, WindowOptions};
use ruvi_core::tab_context::{TabContext, TabContextMap};
use ruvi_modal::{KeyCode, KeyModifiers, ModalEngine, ScopeContext};
use ruvi_protocols::plugin::{self as wire, TabRef};
use serde_json::json;

use super::super::super::host_ui::PluginUi;
use super::super::ChatStep;
use super::*;
use crate::app::plugin_ui::tab_key;
use crate::plugin::PluginHost;

const PLUGIN: &str = "harness";
const DELAY: Duration = Duration::from_millis(500);
const QUESTION: u64 = 2;

type Answered = Receiver<Result<Value, ResponseError>>;

/// A chat with a question that was read, and the moment its answers work.
struct Rig {
    ui: PluginUi,
    editor: EditorState,
    tab: TabId,
    now: Instant,
}

const fn key(code: KeyCode) -> KeyPress {
    KeyPress {
        code,
        modifiers: KeyModifiers::NONE,
    }
}

const fn ch(ch: char) -> KeyPress {
    key(KeyCode::Char(ch))
}

const ENTER: KeyPress = key(KeyCode::Enter);
const ESC: KeyPress = key(KeyCode::Esc);

impl Rig {
    /// A chat `rows` high with a user message and an empty permission block.
    fn new(rows: u16) -> Self {
        let mut ui = PluginUi::default();
        ui.chats.options.question_delay = DELAY;
        let mut editor =
            EditorState::with_options(WindowOptions::default(), Box::new(MemoryClipboard::new()));
        let _ = editor.compute_tab_layout(60, rows);
        let tab = editor.new_tab();
        ui.chats.open(&mut editor, tab, PLUGIN, None);
        let _ = editor.compute_tab_layout(60, rows);
        let mut rig = Self {
            ui,
            editor,
            tab,
            now: Instant::now(),
        };
        rig.append(1, wire::ChatBlockKind::User);
        rig.append(QUESTION, wire::ChatBlockKind::Permission);
        rig
    }

    fn append(&mut self, id: u64, kind: wire::ChatBlockKind) {
        let block = wire::ChatBlock {
            subject: None,
            id,
            kind,
            text: "hi".to_owned(),
            task: None,
        };
        let params = wire::ChatAppendParams {
            tab: TabRef(self.tab.0),
            blocks: vec![block],
        };
        self.ui
            .chats
            .append(&mut self.editor, PLUGIN, params, &[])
            .unwrap();
    }

    fn ask(&mut self, block: u64, message: &str) -> Answered {
        self.ask_as(PLUGIN, block, message)
    }

    fn ask_as(&mut self, plugin: &str, block: u64, message: &str) -> Answered {
        let params = json!({
            "title": "Allow shell?",
            "message": message,
            "choices": [
                { "id": "deny", "label": "Deny", "shortcut": "d" },
                { "id": "allow", "label": "Allow once" },
                { "id": "always", "label": "Always", "shortcut": "a" },
            ],
            "cancelId": "deny",
            "approveId": "allow",
            "chat": { "tab": self.tab.0, "block": block },
        });
        assert!(is_in_chat(&params));
        let params = serde_json::from_value(params).unwrap();
        let (send, answered) = channel();
        let reply = Reply::new(move |result| {
            let _ = send.send(result);
        });
        self.ui
            .chats
            .ask_in(&mut self.editor, plugin, &params, reply);
        answered
    }

    /// Draws a frame, and waits until answers work.
    fn read(&mut self) {
        self.ui.chats.note_shown(&self.editor, self.now);
        self.now += DELAY;
    }

    fn press(&mut self, key: KeyPress) -> bool {
        let mut registry = KeymapRegistry::new();
        let features = crate::keymaps::Features {
            file_tree: None,
            terminal: false,
        };
        crate::keymaps::register_feature_defaults(&mut registry, features);
        self.ui
            .chats
            .answer_key(key, &mut self.editor, &registry, self.now)
    }

    fn text(&self, block: usize) -> &str {
        &self.ui.chats.tabs[0].log.blocks()[block].text
    }
}

fn choice(answered: &Answered) -> String {
    let result = answered.try_recv().expect("answered").unwrap();
    result["choice"].as_str().unwrap().to_owned()
}

fn waits(answered: &Answered) -> bool {
    answered.try_recv().is_err()
}

fn cancelled(answered: &Answered) -> bool {
    let result = answered.try_recv().expect("answered");
    result.is_err_and(|err| err.code == error_codes::REQUEST_CANCELLED)
}

#[test]
fn a_letter_or_the_approve_key_answers_the_selected_question() {
    for (press, id) in [('y', "allow"), ('d', "deny")] {
        let mut rig = Rig::new(20);
        let answered = rig.ask(QUESTION, "wc -w README.md");
        assert_eq!(rig.text(1), "Allow shell?\nwc -w README.md");
        rig.read();
        assert!(!rig.press(ch('2')), "numbers pick nothing");
        assert!(!rig.press(ch('Y')), "its case counts");
        assert!(!rig.press(ch('j')), "j still moves in the chat");
        assert!(!rig.press(ch('a')), "and a still writes");
        assert!(rig.press(ch(press)));
        assert_eq!(choice(&answered), id);
        assert!(!rig.press(ch(press)), "it is over");
    }
}

#[test]
fn the_approve_key_answers_only_on_the_selected_question() {
    let mut rig = Rig::new(20);
    let answered = rig.ask(QUESTION, "wc");
    rig.read();
    rig.ui.chats.step(&mut rig.editor, ChatStep::Up);
    assert!(!rig.press(ch('y')), "on another message `y` copies");
    assert!(waits(&answered));
}

#[test]
fn the_y_of_a_copy_approves_nothing() {
    for keys in ["\"", "\"+", "3", "y", "v", "V"] {
        let mut rig = Rig::new(20);
        let answered = rig.ask(QUESTION, "wc");
        rig.read();
        let mut modal = ModalEngine::new();
        let ctx = ScopeContext::new(rig.editor.active_buffer_id());
        for key in keys.chars() {
            for action in modal.handle_key(ch(key), &ctx) {
                let _ = modal.execute_action(action, &mut rig.editor);
            }
        }
        let windows = PluginHost::default();
        tab_key(&mut rig.ui, &windows, ch('y'), &mut rig.editor, &modal);
        assert!(waits(&answered), "after {keys}");
    }
}

#[test]
fn enter_starts_choosing_and_enter_picks() {
    let mut rig = Rig::new(20);
    let answered = rig.ask(QUESTION, "wc");
    rig.read();
    assert!(rig.press(ENTER));
    assert!(rig.press(ch('x')), "it has every key now");
    assert!(rig.press(ESC));
    assert!(waits(&answered), "leaving it answers nothing");
    assert!(!rig.press(ESC));
    assert!(rig.press(ENTER) && rig.press(ch('j')) && rig.press(ENTER));
    assert_eq!(choice(&answered), "allow");
}

#[test]
fn enter_twice_picks_the_safe_answer() {
    let mut rig = Rig::new(20);
    let answered = rig.ask(QUESTION, "wc");
    rig.read();
    assert!(rig.press(ENTER) && rig.press(ENTER));
    assert_eq!(choice(&answered), "deny");
}

#[test]
fn keys_do_nothing_before_the_question_was_there_for_the_delay() {
    let mut rig = Rig::new(20);
    let answered = rig.ask(QUESTION, "wc");
    assert!(rig.press(ch('y')), "not drawn yet");
    rig.ui.chats.note_shown(&rig.editor, rig.now);
    assert!(rig.press(ch('y')) && rig.press(ENTER) && rig.press(ENTER));
    assert!(waits(&answered));
    rig.now += DELAY;
    assert!(rig.press(ch('y')));
    assert_eq!(choice(&answered), "allow");
}

#[test]
fn another_message_or_the_text_box_keeps_its_keys() {
    let mut rig = Rig::new(20);
    rig.ui.chats.options.question_delay = Duration::ZERO;
    let answered = rig.ask(QUESTION, "wc");
    rig.read();
    let _ = rig.ui.chats.step(&mut rig.editor, ChatStep::First);
    assert!(!rig.press(ch('y')) && !rig.press(ENTER));
    let _ = rig.ui.chats.step(&mut rig.editor, ChatStep::Last);

    let mut tabs = TabContextMap::default();
    let context = TabContext {
        root: ".".into(),
        title: None,
        owner_plugin: Some(PLUGIN.into()),
    };
    tabs.insert(rig.tab, context);
    let params = serde_json::from_value(json!({ "tab": rig.tab.0 })).unwrap();
    rig.ui.docked.open(PLUGIN, params, &tabs).unwrap();
    let (none, modal) = (PluginHost::new(), ModalEngine::new());
    let mut type_key = |k| tab_key(&mut rig.ui, &none, k, &mut rig.editor, &modal);
    assert!(type_key(ch('y')) && type_key(ch('d')) && type_key(ENTER));
    assert!(waits(&answered), "the text box took them");
    assert!(type_key(ESC) && type_key(ch('y')));
    assert_eq!(choice(&answered), "allow");
}

#[test]
fn a_long_question_is_read_to_its_end_first() {
    let mut rig = Rig::new(12);
    let answered = rig.ask(QUESTION, &"line\n".repeat(30));
    // It follows the newest block, so its end shows first.
    rig.read();
    assert!(rig.press(ch('y')));
    assert!(waits(&answered));
    let _ = rig.ui.chats.step(&mut rig.editor, ChatStep::First);
    for _ in 0..60 {
        rig.read();
        let _ = rig.ui.chats.step(&mut rig.editor, ChatStep::Down);
    }
    assert!(rig.press(ch('y')));
    assert_eq!(choice(&answered), "allow");
}

#[test]
fn a_click_on_an_answer_picks_it() {
    let mut rig = Rig::new(20);
    let answered = rig.ask(QUESTION, "wc");
    rig.read();
    let area = chat_area(&rig.editor);
    let chat = &rig.ui.chats.tabs[0];
    let layout = chat.layout_for(area.width);
    let kinds = layout.rows.iter().map(|r| r.kind);
    let at = kinds
        .take_while(|k| !matches!(k, ChatRowKind::Answer { index: 1, .. }))
        .count();
    let row = area.row + u16::try_from(at - chat.view.top).unwrap();
    drop(layout);
    let mut click = |col| {
        rig.ui
            .chats
            .click_answer(&mut rig.editor, (area.col + col, row), rig.now)
    };
    assert!(click(50), "the whole row is the answer");
    assert_eq!(choice(&answered), "allow");
}

#[test]
fn a_question_that_leaves_the_chat_is_cancelled() {
    let mut rig = Rig::new(20);
    let answered = rig.ask(QUESTION, "wc");
    let params = wire::ChatUpdateParams {
        tab: TabRef(rig.tab.0),
        block: QUESTION,
        task: None,
        text: "rm -rf".to_owned(),
    };
    rig.ui
        .chats
        .update(&mut rig.editor, PLUGIN, params)
        .unwrap();
    assert!(cancelled(&answered), "its text changed");
    assert_eq!(rig.ui.chats.tabs[0].log.blocks()[1].answers.len(), 0);

    let answered = rig.ask(QUESTION, "wc");
    rig.ui.chats.retain(&rig.editor, &[]);
    assert!(cancelled(&answered), "its plugin stopped");
}

#[test]
fn a_question_needs_a_free_block_of_the_plugins_own_chat() {
    let mut rig = Rig::new(20);
    let first = rig.ask(QUESTION, "wc");
    let refused = |answered: Answered| answered.try_recv().unwrap().is_err();
    assert!(refused(rig.ask(QUESTION, "again")));
    assert!(refused(rig.ask(7, "no such block")));
    assert!(refused(rig.ask_as("other", 1, "not its chat")));
    assert!(waits(&first));
}

#[test]
fn a_new_question_does_not_take_the_place_of_the_one_being_answered() {
    let mut rig = Rig::new(30);
    let first = rig.ask(QUESTION, "first");
    rig.read();
    assert!(rig.press(ENTER));
    rig.append(3, wire::ChatBlockKind::Permission);
    let second = rig.ask(3, "second");
    rig.read();
    assert!(rig.press(ch('y')));
    assert_eq!(choice(&first), "allow");
    assert!(waits(&second));
}

fn ask_long_choices(rig: &mut Rig, block: u64) -> Answered {
    let params = json!({
        "title": "Allow shell?",
        "message": "Run cargo test --workspace",
        "choices": [
            { "id": "deny", "label": "Deny running this command right now here", "shortcut": "d" },
            { "id": "allow", "label": "Allow running this shell command once ok" },
            { "id": "always", "label": "Always allow running this shell command!", "shortcut": "a" },
        ],
        "cancelId": "deny",
        "approveId": "allow",
        "chat": { "tab": rig.tab.0, "block": block },
    });
    let params = serde_json::from_value(params).unwrap();
    let (send, answered) = channel();
    let reply = Reply::new(move |result| {
        let _ = send.send(result);
    });
    rig.ui.chats.ask_in(&mut rig.editor, PLUGIN, &params, reply);
    answered
}

#[test]
fn narrow_pane_wraps_choices_and_allows_keyboard_after_delay() {
    use ruvi_core::layout::Rect;

    for width in [20u16, 30] {
        let mut rig = Rig::new(30);
        rig.editor.set_last_layout_area(Rect {
            row: 0,
            col: 0,
            width,
            height: 30,
        });
        let answered = ask_long_choices(&mut rig, QUESTION);

        // Premature input before drawing or delay is rejected.
        assert!(rig.press(ch('y')));
        assert!(waits(&answered), "width {width}: not shown yet");
        rig.ui.chats.note_shown(&rig.editor, rig.now);
        assert!(rig.press(ENTER));
        assert!(!rig.press(ch('j')), "choosing did not start before delay");
        assert!(waits(&answered), "width {width}: delay not elapsed");

        // Once all wrapped rows were shown for question_delay, Enter + j + Enter works.
        rig.now += DELAY;
        assert!(rig.press(ENTER) && rig.press(ch('j')) && rig.press(ENTER));
        assert_eq!(choice(&answered), "allow");
    }
}

#[test]
fn narrow_pane_click_on_wrapped_continuation_row_selects_choice() {
    use ruvi_core::layout::Rect;

    let mut rig = Rig::new(30);
    rig.editor.set_last_layout_area(Rect {
        row: 0,
        col: 0,
        width: 20,
        height: 30,
    });
    let answered = ask_long_choices(&mut rig, QUESTION);

    let area = chat_area(&rig.editor);
    let continuation_row = {
        let chat = &rig.ui.chats.tabs[0];
        let layout = chat.layout_for(area.width);
        let idx = layout
            .rows
            .iter()
            .position(|r| {
                matches!(
                    r.kind,
                    ChatRowKind::Answer {
                        index: 1,
                        first: false,
                        ..
                    }
                )
            })
            .expect("choice 1 should wrap to a continuation row at width 20");
        area.row + u16::try_from(idx - chat.view.top).unwrap()
    };

    // Premature click before read + delay is rejected.
    assert!(
        rig.ui
            .chats
            .click_answer(&mut rig.editor, (area.col + 4, continuation_row), rig.now)
    );
    assert!(waits(&answered), "premature click must not answer");

    rig.read();
    assert!(
        rig.ui
            .chats
            .click_answer(&mut rig.editor, (area.col + 4, continuation_row), rig.now)
    );
    assert_eq!(choice(&answered), "allow");
}
