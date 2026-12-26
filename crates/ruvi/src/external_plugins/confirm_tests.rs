//! Tests for plugin `ui/confirm` validation, anti-spoofing, FIFO queueing,
//! reusable `DialogSnapshot` input/rendering, and plugin crash cleanup.

use ruvi_core::editor::EditorState;
use ruvi_core::overlays::{DialogChoice, DialogInput, DialogSnapshot};
use ruvi_modal::{KeyCode, KeyModifiers, KeyPress, ModalEngine};
use ruvi_protocols::jsonrpc::error_codes;
use ruvi_protocols::plugin::{ConfirmChoice, UiConfirmParams, UiConfirmResult};
use ruvi_tui::ui::{
    CellGrid, MouseButton, MouseEvent, MouseKind, UiTheme, is_unsafe_control,
    render_snapshot_to_grid,
};

use super::*;
use crate::app::dialog::{
    DialogOwner, DialogState, LspTrustPrompt, draw_for_test, feed_with_state, input_for_key,
    input_for_mouse,
};

struct Harness {
    editor: EditorState,
    modal: ModalEngine,
    dialog: DialogState,
    queue: ConfirmQueue<u64>,
}

impl Harness {
    fn new() -> Self {
        Self {
            editor: EditorState::new(),
            modal: ModalEngine::new(),
            dialog: DialogState::new(),
            queue: ConfirmQueue::new(),
        }
    }

    fn present(&mut self) -> bool {
        let presented = self
            .dialog
            .try_present_confirm(&mut self.editor, &mut self.queue);
        if presented {
            draw_for_test(&mut self.editor);
        }
        presented
    }

    fn feed(&mut self, input: DialogInput) -> (bool, Option<ConfirmReply<u64>>) {
        feed_with_state(
            input,
            &mut self.editor,
            &mut self.modal,
            None,
            &mut self.dialog,
            &mut self.queue,
        )
    }

    fn feed_key(&mut self, key: KeyPress) -> (bool, Option<ConfirmReply<u64>>) {
        self.feed(input_for_key(key).expect("key decoded"))
    }

    fn open(&mut self, id: u64, params: &UiConfirmParams) {
        self.queue.enqueue("ruvi-mcp", id, params).unwrap();
        assert!(self.present());
    }
}

fn press(code: KeyCode) -> KeyPress {
    KeyPress::new(code, KeyModifiers::default())
}

fn ctrl(c: char) -> KeyPress {
    KeyPress::new(
        KeyCode::Char(c),
        KeyModifiers {
            ctrl: true,
            ..KeyModifiers::default()
        },
    )
}

fn choice(id: &str, label: &str, shortcut: Option<char>) -> ConfirmChoice {
    ConfirmChoice {
        id: id.to_owned(),
        label: label.to_owned(),
        shortcut,
    }
}

fn mcp_connect_params(cancel_id: Option<&str>) -> UiConfirmParams {
    UiConfirmParams {
        title: "Allow MCP client?".to_owned(),
        message: "Claude Code wants to connect to Ruvi.\nAllow this session?".to_owned(),
        choices: vec![
            choice("once", "Allow once", Some('o')),
            choice("always", "Always allow", Some('a')),
            choice("no", "Deny", Some('n')),
        ],
        cancel_id: cancel_id.map(str::to_owned),
        default_id: None,
        chat: None,
    }
}

fn simple_params(title: &str) -> UiConfirmParams {
    UiConfirmParams {
        title: title.to_owned(),
        message: "Proceed?".to_owned(),
        choices: vec![choice("yes", "Yes", None), choice("no", "No", None)],
        cancel_id: None,
        default_id: None,
        chat: None,
    }
}

fn lsp_trust_dialog() -> DialogSnapshot {
    DialogSnapshot::new(
        "Trust this folder?",
        vec!["The language server rust-analyzer wants to start.".to_owned()],
        vec![
            DialogChoice::new("Trust", Some('y')),
            DialogChoice::new("Not now", Some('n')),
        ],
        1,
    )
}

#[test]
fn multi_choice_selection_via_shortcut_arrows_enter_and_number() {
    let mut h = Harness::new();

    // 1. Explicit shortcut key 'a' (case-insensitive 'A') picks "always".
    h.open(10, &mcp_connect_params(None));
    let (redraw, reply) = h.feed_key(press(KeyCode::Char('A')));
    assert!(redraw && !h.dialog.is_open() && h.editor.dialog().is_none());
    assert_eq!(
        reply,
        Some(ConfirmReply {
            plugin: "ruvi-mcp".to_owned(),
            request_id: 10,
            result: UiConfirmResult {
                choice: Some("always".to_owned()),
            },
        })
    );

    // 2. Safe by default: Enter without moving picks cancel choice ("no").
    h.open(11, &mcp_connect_params(None));
    let (redraw, reply) = h.feed_key(press(KeyCode::Enter));
    assert!(redraw);
    assert_eq!(reply.unwrap().result.choice.as_deref(), Some("no"));

    // 3. Arrows (Down, Down) from default index 2 wraps to 0 then 1 ("always").
    h.open(12, &mcp_connect_params(None));
    for key in [KeyCode::Down, KeyCode::Down] {
        let (redraw, reply) = h.feed_key(press(key));
        assert!(redraw && reply.is_none());
    }
    let (redraw, reply) = h.feed_key(press(KeyCode::Enter));
    assert!(redraw);
    assert_eq!(reply.unwrap().result.choice.as_deref(), Some("always"));

    // 4. Omitted shortcuts ignore digits and letters; navigation + Enter picks "yes".
    h.open(13, &simple_params("No shortcuts"));
    for key in ['1', '2', 'y', 'o'] {
        let (redraw, reply) = h.feed_key(press(KeyCode::Char(key)));
        assert!(!redraw && reply.is_none() && h.dialog.is_open(), "{key}");
    }
    assert_eq!(h.feed_key(press(KeyCode::Down)), (true, None));
    let (redraw, reply) = h.feed_key(press(KeyCode::Enter));
    assert!(redraw);
    assert_eq!(reply.unwrap().result.choice.as_deref(), Some("yes"));

    // 5. Explicit digit shortcut '1' still works via DialogInput::Shortcut.
    let explicit_digit = UiConfirmParams {
        choices: vec![choice("one", "First", Some('1')), choice("no", "No", None)],
        ..simple_params("Explicit digit")
    };
    h.open(14, &explicit_digit);
    let (_, reply) = h.feed_key(press(KeyCode::Char('1')));
    assert_eq!(reply.unwrap().result.choice.as_deref(), Some("one"));
}

#[test]
fn multi_choice_selection_via_mouse_click_and_rendered_dialog() {
    let mut h = Harness::new();
    h.queue
        .enqueue("ruvi-mcp", 20, &mcp_connect_params(None))
        .unwrap();
    assert!(h.present());

    let dialog_snap = h.editor.dialog().unwrap().clone();
    let render_snap = h.editor.render_snapshot("NORMAL", None, None);
    let mut grid = CellGrid::new(100, 30);
    render_snapshot_to_grid(&render_snap, &mut grid, &UiTheme::default());
    let rows: Vec<String> = (0..grid.height()).map(|r| grid.row_raw_text(r)).collect();

    assert!(
        rows.iter()
            .any(|r| r.contains("Plugin ruvi-mcp: Allow MCP client?"))
    );
    assert!(
        rows.iter()
            .any(|r| r.contains("j/k move · Enter choose · Esc cancel"))
    );

    let always_row = rows
        .iter()
        .position(|r| r.contains("Always allow"))
        .expect("choice row rendered");
    let col = rows[always_row]
        .chars()
        .position(|c| c == 'A')
        .expect("choice label rendered");
    let mouse = MouseEvent {
        kind: MouseKind::Down(MouseButton::Left),
        column: u16::try_from(col).unwrap(),
        row: u16::try_from(always_row).unwrap(),
        modifiers: ruvi_tui::ui::KeyModifiers::default(),
    };
    let input = input_for_mouse(&dialog_snap, mouse, 100, 30).expect("click hits choice");
    assert_eq!(input, DialogInput::Pick(1));

    let (redraw, reply) = h.feed(input);
    assert!(redraw);
    assert_eq!(
        reply,
        Some(ConfirmReply {
            plugin: "ruvi-mcp".to_owned(),
            request_id: 20,
            result: UiConfirmResult {
                choice: Some("always".to_owned()),
            },
        })
    );
}

#[test]
fn cancel_via_esc_q_and_ctrl_c_returns_none_or_cancel_id() {
    let mut h = Harness::new();

    // Without cancel_id -> Esc returns choice: None.
    h.open(1, &mcp_connect_params(None));
    let (_, reply) = h.feed_key(press(KeyCode::Esc));
    assert_eq!(
        reply,
        Some(ConfirmReply {
            plugin: "ruvi-mcp".to_owned(),
            request_id: 1,
            result: UiConfirmResult { choice: None },
        })
    );

    // With cancel_id matching a choice ("no") -> 'q' returns Some("no").
    h.open(2, &mcp_connect_params(Some("no")));
    let (_, reply) = h.feed_key(press(KeyCode::Char('q')));
    assert_eq!(reply.unwrap().result.choice.as_deref(), Some("no"));

    // With custom non-empty cancel_id -> <C-c> returns that cancel_id.
    h.open(3, &mcp_connect_params(Some("dismissed")));
    let (_, reply) = h.feed_key(ctrl('c'));
    assert_eq!(reply.unwrap().result.choice.as_deref(), Some("dismissed"));
}

#[test]
fn anti_spoofing_prefix_and_control_bidi_sanitization() {
    let params = UiConfirmParams {
        title: "\x1b[31mTrust this folder?\u{202E}\x07\nFake".to_owned(),
        message: "Line 1\x1b]0;pwn\x07\r\nLine 2\u{2066}bidi\u{009B}2J\n\n\tIndented".to_owned(),
        choices: vec![choice("ok", "\x1b[1mAllow\u{202E}\x7f", None)],
        cancel_id: None,
        default_id: None,
        chat: None,
    };
    let validated = validate_confirm("evil\n\u{202E}plugin", &params).unwrap();
    let snap = validated.snapshot();

    assert!(
        snap.title
            .starts_with("Plugin evil<U+000A><U+202E>plugin: ")
    );
    assert!(!snap.title.chars().any(is_unsafe_control));
    assert_eq!(snap.body.len(), 3, "safe newlines become paragraphs");
    assert!(snap.body.iter().all(|p| !p.chars().any(is_unsafe_control)));
    assert!(snap.body[0].contains("Line 1") && snap.body[1].contains("Line 2"));
    assert!(snap.body[2].contains("Indented"));
    assert!(!snap.choices[0].label.chars().any(is_unsafe_control));
    assert_eq!(snap.choices[0].shortcut, None);

    let empty_title = UiConfirmParams {
        title: "   \x1b\u{202E}".to_owned(),
        ..simple_params("")
    };
    assert_eq!(
        validate_confirm("mcp", &empty_title).unwrap().title(),
        "Plugin mcp: Confirm"
    );
}

#[test]
fn validation_rejects_bad_choice_counts_duplicates_and_empty_labels() {
    let make = |choices| UiConfirmParams {
        choices,
        ..simple_params("T")
    };
    // 0 choices and >9 choices.
    assert_eq!(
        validate_confirm("p", &make(Vec::new())).unwrap_err().code,
        error_codes::INVALID_PARAMS
    );
    let ten = (0..=MAX_CONFIRM_CHOICES)
        .map(|i| choice(&format!("c{i}"), &format!("Choice {i}"), None))
        .collect();
    assert_eq!(
        validate_confirm("p", &make(ten)).unwrap_err().code,
        error_codes::INVALID_PARAMS
    );
    // Duplicate IDs.
    let dup = make(vec![choice("dup", "One", None), choice("dup", "Two", None)]);
    assert_eq!(
        validate_confirm("p", &dup).unwrap_err().code,
        error_codes::INVALID_PARAMS
    );
    // Empty or control-only labels.
    for bad_label in ["", "   ", "\x1b\u{202E}"] {
        let err = validate_confirm("p", &make(vec![choice("ok", bad_label, None)])).unwrap_err();
        assert_eq!(err.code, error_codes::INVALID_PARAMS, "{bad_label:?}");
    }
}

#[test]
fn validation_rejects_oversized_strings_bad_ids_and_normalizes_shortcuts() {
    for bad_id in ["", "   ", "ok\x1b", &"a".repeat(MAX_ID_CHARS + 1)] {
        let mut p = simple_params("T");
        p.choices[0].id = bad_id.to_owned();
        assert_eq!(
            validate_confirm("p", &p).unwrap_err().code,
            error_codes::INVALID_PARAMS
        );
        let mut p2 = simple_params("T");
        p2.cancel_id = Some(bad_id.to_owned());
        assert_eq!(
            validate_confirm("p", &p2).unwrap_err().code,
            error_codes::INVALID_PARAMS
        );
    }

    let mut big = simple_params(&"x".repeat(MAX_TITLE_CHARS + 1));
    assert_eq!(
        validate_confirm("p", &big).unwrap_err().code,
        error_codes::INVALID_PARAMS
    );
    big.title = "ok".to_owned();
    big.message = "m".repeat(MAX_MESSAGE_CHARS + 1);
    assert_eq!(
        validate_confirm("p", &big).unwrap_err().code,
        error_codes::INVALID_PARAMS
    );
    big.message = "ok".to_owned();
    big.choices[0].label = "l".repeat(MAX_LABEL_CHARS + 1);
    assert_eq!(
        validate_confirm("p", &big).unwrap_err().code,
        error_codes::INVALID_PARAMS
    );

    for bad in ['\x1b', '\n', ' ', '\u{202E}'] {
        let mut p = simple_params("T");
        p.choices[0].shortcut = Some(bad);
        assert_eq!(
            validate_confirm("p", &p).unwrap_err().code,
            error_codes::INVALID_PARAMS
        );
    }

    let p = UiConfirmParams {
        choices: vec![
            choice("a", "Quit", Some('q')),
            choice("b", "Yes", Some('y')),
            choice("c", "Also Yes", Some('Y')),
        ],
        ..simple_params("Shortcuts")
    };
    let v = validate_confirm("p", &p).unwrap();
    assert_eq!(v.snapshot().choices[0].shortcut, None);
    assert_eq!(v.snapshot().choices[1].shortcut, Some('y'));
    assert_eq!(v.snapshot().choices[2].shortcut, None);
}

#[test]
fn fifo_queue_waits_for_lsp_trust_and_other_plugin_confirms() {
    let mut h = Harness::new();

    assert!(h.dialog.open_lsp_trust(&mut h.editor, lsp_trust_dialog()));
    assert_eq!(
        h.dialog.owner(),
        Some(&DialogOwner::LspTrust(LspTrustPrompt))
    );

    h.queue
        .enqueue("alpha", 101, &simple_params("First"))
        .unwrap();
    h.queue
        .enqueue("beta", 102, &simple_params("Second"))
        .unwrap();
    assert_eq!(h.queue.pending_len(), 2);
    assert!(!h.present(), "must not clobber active LSP trust dialog");

    let (redraw, reply) = h.feed(DialogInput::Cancel);
    assert!(redraw && reply.is_none() && !h.dialog.is_open());

    // Alpha activates first (FIFO); neither LSP trust nor beta can clobber it.
    assert!(h.present());
    assert_eq!(h.editor.dialog().unwrap().title, "Plugin alpha: First");
    assert!(!h.dialog.open_lsp_trust(&mut h.editor, lsp_trust_dialog()));
    assert!(!h.present());

    assert_eq!(h.feed(DialogInput::Confirm).1.unwrap().request_id, 101);
    assert!(h.present());
    assert_eq!(h.editor.dialog().unwrap().title, "Plugin beta: Second");
    let reply = h.feed(DialogInput::Pick(1)).1.unwrap();
    assert_eq!(reply.plugin, "beta");
    assert_eq!(reply.request_id, 102);
    assert_eq!(reply.result.choice.as_deref(), Some("no"));
    assert!(h.queue.is_empty());
}

#[test]
fn drop_plugin_cancels_active_and_queued_only_for_that_plugin() {
    let mut h = Harness::new();
    h.queue
        .enqueue("crasher", 1, &simple_params("Active"))
        .unwrap();
    h.queue
        .enqueue("healthy", 2, &simple_params("Keep me"))
        .unwrap();
    h.queue
        .enqueue("crasher", 3, &simple_params("Queued"))
        .unwrap();
    assert_eq!(h.queue.owners(), BTreeSet::from(["crasher", "healthy"]));

    assert!(h.present());
    assert_eq!(h.queue.active().unwrap().plugin, "crasher");

    // Dropping a queued-only plugin leaves another plugin's active dialog open.
    let mut other = Harness::new();
    other
        .queue
        .enqueue("crasher", 1, &simple_params("Active"))
        .unwrap();
    other
        .queue
        .enqueue("healthy", 2, &simple_params("Queued"))
        .unwrap();
    assert!(other.present());
    let dropped_other = other
        .dialog
        .drop_plugin(&mut other.editor, &mut other.queue, "healthy");
    assert!(!dropped_other.active_dropped);
    assert_eq!(dropped_other.dropped, vec![("healthy".to_owned(), 2)]);
    assert!(other.dialog.is_open() && other.editor.dialog().is_some());

    // Dropping active plugin clears active + queued for it only; healthy stays.
    let dropped = h.dialog.drop_plugin(&mut h.editor, &mut h.queue, "crasher");
    assert!(dropped.active_dropped);
    assert_eq!(
        dropped.dropped,
        vec![("crasher".to_owned(), 1), ("crasher".to_owned(), 3)]
    );
    assert!(!h.dialog.is_open() && h.editor.dialog().is_none());
    assert!(!h.queue.has_active() && h.queue.pending_len() == 1);
    assert_eq!(h.queue.owners(), BTreeSet::from(["healthy"]));

    assert!(h.present());
    assert_eq!(h.editor.dialog().unwrap().title, "Plugin healthy: Keep me");
    let none = h.dialog.drop_plugin(&mut h.editor, &mut h.queue, "unknown");
    assert!(none.is_empty() && h.dialog.is_open());
}

#[test]
fn per_plugin_pending_limit_prevents_unbounded_queueing() {
    let mut queue = ConfirmQueue::new();
    for i in 0..MAX_PENDING_PER_PLUGIN {
        queue
            .enqueue("flood", i as u64, &simple_params("Confirm"))
            .unwrap();
    }
    let err = queue
        .enqueue("flood", 999, &simple_params("Overflow"))
        .unwrap_err();
    assert_eq!(err.code, error_codes::REQUEST_FAILED);
    queue
        .enqueue("other", 1000, &simple_params("Fine"))
        .unwrap();
}
