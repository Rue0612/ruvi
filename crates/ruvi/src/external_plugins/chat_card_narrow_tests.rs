//! Questions in a chat too narrow for their answers on one row each.

use ruvi_core::layout::Rect;

use super::*;

const COLS: u16 = 24;
const TALL: u16 = 40;

fn resize(rig: &mut Rig, width: u16, height: u16) {
    let area = Rect {
        row: 0,
        col: 0,
        width,
        height,
    };
    rig.editor.set_last_layout_area(area);
}

fn sized(cols: u16, rows: u16) -> Rig {
    let mut rig = Rig::new(rows);
    resize(&mut rig, cols, rows);
    rig
}

/// Asks with answers that take two rows each in [`COLS`] columns.
fn ask_long(rig: &mut Rig) -> Answered {
    let params = json!({
        "title": "Allow shell?",
        "message": "cargo test",
        "choices": [
            { "id": "deny", "label": "Deny this command and stop", "shortcut": "d" },
            { "id": "allow", "label": "Allow this command only once" },
            { "id": "always", "label": "Always allow this command here", "shortcut": "w" },
        ],
        "cancelId": "deny",
        "approveId": "allow",
        "chat": { "tab": rig.tab.0, "block": QUESTION },
    });
    let params = serde_json::from_value(params).unwrap();
    let (send, answered) = channel();
    let reply = Reply::new(move |result| {
        let _ = send.send(result);
    });
    rig.ui.chats.ask_in(&mut rig.editor, PLUGIN, &params, reply);
    answered
}

/// The rows of the chat on the screen.
fn screen(rig: &Rig) -> Vec<String> {
    let area = chat_area(&rig.editor);
    let (cols, rows) = (area.col + area.width, area.row + area.height);
    let mut grid = ruvi_tui::ui::CellGrid::new(cols, rows);
    let theme = ruvi_tui::ui::UiTheme::default();
    rig.ui.chats.render(&rig.editor, &mut grid, &theme, false);
    (0..rows)
        .map(|r| grid.row_text(r).trim_end().to_owned())
        .collect()
}

/// The screen row that holds `text`.
fn row_of(rig: &Rig, text: &str) -> Option<u16> {
    let at = screen(rig).iter().position(|row| row.contains(text))?;
    u16::try_from(at).ok()
}

#[test]
fn long_answers_take_more_rows_and_can_be_picked() {
    let mut rig = sized(COLS, TALL);
    let answered = ask_long(&mut rig);
    rig.read();
    let rows = screen(&rig);
    let at = rows.iter().position(|r| r.contains("d  Deny")).unwrap();
    let expected = [
        "▎ d  Deny this command",
        "▎    and stop",
        "▎ y  Allow this command",
        "▎    only once",
        "▎ w  Always allow this",
        "▎    command here",
    ];
    assert_eq!(rows[at..at + expected.len()], expected);
    assert!(rig.press(ch('y')));
    assert_eq!(choice(&answered), "allow");
}

#[test]
fn a_click_on_any_row_of_an_answer_picks_it() {
    for text in ["Allow this", "only once"] {
        let mut rig = sized(COLS, TALL);
        let answered = ask_long(&mut rig);
        let click = |rig: &mut Rig| {
            let row = row_of(rig, text).unwrap();
            let at = (chat_area(&rig.editor).col, row);
            rig.ui.chats.click_answer(&mut rig.editor, at, rig.now)
        };
        assert!(click(&mut rig));
        assert!(waits(&answered), "not read yet");
        rig.read();
        assert!(click(&mut rig));
        assert_eq!(choice(&answered), "allow");
    }
}

/// Goes from the end of the question to its start, half a screen at a time.
fn go_up(rig: &mut Rig) {
    while row_of(rig, "Allow shell?").is_none() {
        assert!(
            rig.ui
                .chats
                .step(&mut rig.editor, ChatStep::HalfPage(false))
        );
    }
}

#[test]
fn the_rest_of_a_long_answer_is_read_too() {
    let mut rig = sized(COLS, 12);
    let answered = ask_long(&mut rig);
    go_up(&mut rig);
    rig.read();
    let mut unread = 0;
    while row_of(&rig, "command here").is_none() {
        assert!(rig.press(ch('y')));
        assert!(waits(&answered), "the last answer was not on the screen");
        unread += 1;
        let _ = rig.ui.chats.step(&mut rig.editor, ChatStep::Scroll(1));
        rig.read();
    }
    assert!(unread > 0);
    let _ = rig.ui.chats.step(&mut rig.editor, ChatStep::HalfPage(true));
    rig.read();
    assert!(rig.press(ch('y')));
    assert_eq!(choice(&answered), "allow");
}

#[test]
fn another_width_must_be_read_again() {
    let mut rig = sized(60, 12);
    let answered = ask_long(&mut rig);
    rig.read();
    resize(&mut rig, COLS, 12);
    rig.read();
    assert!(rig.press(ch('y')));
    assert!(waits(&answered), "its start is not on the screen");
}

#[test]
fn the_answer_being_chosen_is_on_the_screen() {
    let mut rig = sized(COLS, 9);
    let answered = ask_long(&mut rig);
    go_up(&mut rig);
    for _ in 0..TALL {
        rig.read();
        let _ = rig.ui.chats.step(&mut rig.editor, ChatStep::Scroll(1));
    }
    assert_eq!(row_of(&rig, "Deny this"), None, "the view is at the end");
    assert!(rig.press(ENTER));
    for (start, end) in [
        ("Deny this", "and stop"),
        ("Allow this", "only once"),
        ("Always allow", "command here"),
        ("Deny this", "and stop"),
    ] {
        let rows = screen(&rig);
        assert!(row_of(&rig, start).is_some(), "{start}: {rows:?}");
        assert!(row_of(&rig, end).is_some(), "{end}: {rows:?}");
        assert!(rig.press(ch('j')));
    }
    assert!(rig.press(ENTER));
    assert_eq!(choice(&answered), "allow");
}

#[test]
fn a_chat_too_narrow_to_read_an_answer_takes_none() {
    let mut rig = sized(12, TALL);
    let answered = ask_long(&mut rig);
    rig.read();
    assert!(row_of(&rig, "Widen").is_some(), "{:?}", screen(&rig));
    for key in [ch('y'), ch('d'), ENTER, ch('j'), ENTER] {
        rig.press(key);
    }
    let area = chat_area(&rig.editor);
    for row in area.row..area.row + area.height {
        let _ = rig
            .ui
            .chats
            .click_answer(&mut rig.editor, (area.col, row), rig.now);
    }
    assert!(waits(&answered));
}

#[test]
fn j_and_k_read_a_question_taller_than_the_window() {
    let mut rig = sized(COLS, 8);
    let answered = ask_long(&mut rig);
    for _ in 0..TALL {
        rig.read();
        let _ = rig.ui.chats.step(&mut rig.editor, ChatStep::Up);
    }
    for _ in 0..TALL {
        rig.read();
        let _ = rig.ui.chats.step(&mut rig.editor, ChatStep::Down);
    }
    assert!(rig.press(ch('y')));
    assert_eq!(choice(&answered), "allow");
}
