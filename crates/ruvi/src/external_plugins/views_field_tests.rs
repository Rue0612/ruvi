use ruvi_protocols::plugin::{Span, UiKeyParams, ViewKey};

use super::super::ViewSizes;
use super::*;
use crate::plugin::Plugin;

const TERM: (u16, u16) = (100, 30);
const CODE: &str = "4/0AfJohXk9-a-long-sign-in-code-abcdef";

fn windows() -> PluginViews {
    let mut views = PluginViews::new(ViewSizes {
        float_width: 60,
        float_height: 70,
        panel_width: 40,
        panel_height: 40,
    });
    views.set_screen(Some(TERM));
    views
}

/// The window of the drawing: two lines, the field, then two choices.
fn sign_in(mask: Option<FieldMask>) -> View {
    let line = |text: &str| {
        vec![Span {
            text: text.to_owned(),
            ..Span::default()
        }]
    };
    View {
        lines: ["Paste the code.", "", "", "Copy the link", "Cancel"]
            .map(line)
            .to_vec(),
        list: true,
        keys: vec![ViewKey {
            key: "<CR>".to_owned(),
            action: "choose".to_owned(),
            desc: "choose".to_owned(),
        }],
        field: Some(ViewField {
            label: "Code".to_owned(),
            mask,
            at: Some(2),
        }),
        ..View::default()
    }
}

fn press(views: &mut PluginViews, code: KeyCode) {
    views.handle_key_inner(
        KeyPress::new(code, ruvi_modal::KeyModifiers::default()),
        TERM,
    );
}

fn type_in(views: &mut PluginViews, text: &str) {
    for ch in text.chars() {
        press(views, KeyCode::Char(ch));
    }
}

fn screen(views: &PluginViews) -> (String, Option<(u16, u16)>) {
    use crate::plugin::Plugin as _;
    let mut grid = CellGrid::new(TERM.0, TERM.1);
    views.render(&mut grid, &UiTheme::default());
    let rows: Vec<_> = (0..grid.height()).map(|r| grid.row_text(r)).collect();
    (rows.join("\n"), grid.cursor_pos())
}

fn sent(views: &mut PluginViews) -> Vec<(String, String)> {
    let texts = views.take_outgoing().into_iter().map(|out| match out {
        Outgoing::Field { plugin, params } => (plugin, params.text),
        other => panic!("only a text was expected, not {other:?}"),
    });
    texts.collect()
}

#[test]
fn the_field_has_the_keys_first_and_enter_sends_and_empties_it() {
    let mut views = windows();
    views.open("tools", sign_in(None)).unwrap();
    assert!(screen(&views).1.is_some(), "the cursor is in the field");
    press(&mut views, KeyCode::Enter);
    assert_eq!(views.take_outgoing(), [], "nothing to send");
    type_in(&mut views, "qjk g");
    assert!(screen(&views).0.contains("qjk g"));
    press(&mut views, KeyCode::Enter);
    assert_eq!(sent(&mut views), [("tools".into(), "qjk g".into())]);
    press(&mut views, KeyCode::Up);
    assert!(!screen(&views).0.contains("qjk g"), "no history of it");
    press(&mut views, KeyCode::Esc);
    let out = views.take_outgoing();
    assert!(matches!(out[..], [Outgoing::Closed { .. }]), "{out:?}");
}

#[test]
fn a_paste_waits_for_enter_and_goes_to_the_field_from_the_choices_too() {
    let mut views = windows();
    views.open("tools", sign_in(None)).unwrap();
    press(&mut views, KeyCode::Tab);
    assert!(views.field_paste(&format!("{CODE}\n")));
    assert_eq!(views.take_outgoing(), []);
    press(&mut views, KeyCode::Enter);
    assert_eq!(sent(&mut views), [("tools".into(), CODE.into())]);
}

#[test]
fn tab_moves_to_the_choices_and_back_and_the_text_stays() {
    let mut views = windows();
    let view = views.open("tools", sign_in(None)).unwrap();
    type_in(&mut views, "code");
    press(&mut views, KeyCode::Tab);
    assert_eq!(screen(&views).1, None);
    for key in ['k', 'j', 'j', 'j'] {
        // The first `k` goes back to the field, so it takes the next key.
        press(&mut views, KeyCode::Char(key));
    }
    assert!(screen(&views).0.contains("codejjj"));
    press(&mut views, KeyCode::BackTab);
    press(&mut views, KeyCode::Char('j'));
    press(&mut views, KeyCode::Enter);
    let params = UiKeyParams {
        view,
        action: "choose".to_owned(),
        line: Some(4),
    };
    let plugin = "tools".to_owned();
    assert_eq!(views.take_outgoing(), [Outgoing::Key { plugin, params }]);
}

#[test]
fn the_screen_hides_what_the_mask_says() {
    let shown = |mask, text: &str| {
        let mut views = windows();
        views.open("tools", sign_in(mask)).unwrap();
        assert!(views.field_paste(text));
        screen(&views).0
    };
    let (all, start) = (Some(FieldMask::All), Some(FieldMask::AllButStart));
    assert!(shown(None, CODE).contains(CODE));
    let hidden = shown(all, CODE);
    assert!(hidden.contains(&"•".repeat(CODE.len())) && !hidden.contains("4/"));
    let rest = "•".repeat(CODE.len() - START_CHARS);
    let ends = |text: &str, end: &str| text.lines().any(|line| line.trim_end().ends_with(end));
    let readable = format!(" {}{rest}", &CODE[..START_CHARS]);
    assert!(ends(&shown(start, CODE), &readable));
    let third = shown(start, "hunter2");
    assert!(ends(&third, " hu•••••"), "a third at most");
}

#[test]
fn an_update_keeps_the_text_only_for_the_same_label_and_mask() {
    let hide = Some(FieldMask::All);
    let left = |change: fn(&mut View)| {
        let mut views = windows();
        let id = views.open("tools", sign_in(hide)).unwrap();
        type_in(&mut views, "code");
        let mut next = sign_in(hide);
        change(&mut next);
        views.update("tools", id, next).unwrap();
        views.is_writing()
    };
    assert!(left(|view| view.lines[0].clear()));
    assert!(left(|view| view.field.as_mut().unwrap().at = None));
    assert!(!left(|view| view.field.as_mut().unwrap().mask = None));
    assert!(!left(
        |view| view.field.as_mut().unwrap().label = "Name".to_owned()
    ));
    assert!(!left(|view| view.field = None));
}

/// Another plugin could otherwise open its own field just before a paste.
#[test]
fn the_window_of_another_plugin_goes_under_a_field_with_the_keys() {
    let mut views = windows();
    let mine = views.open("tools", sign_in(None)).unwrap();
    views.open("other", sign_in(None)).unwrap();
    assert!(views.field_paste(CODE));
    press(&mut views, KeyCode::Enter);
    assert_eq!(sent(&mut views), [("tools".into(), CODE.into())]);
    views.open("tools", View::default()).unwrap();
    assert!(
        !views.field_paste(CODE),
        "a window of the same plugin is on top"
    );
    press(&mut views, KeyCode::Esc);
    views.close("tools", mine).unwrap();
    assert_eq!(views.front_owner(), Some("other"));
}

#[test]
fn nothing_is_written_in_a_field_that_is_not_on_the_screen() {
    let mut views = windows();
    views.open("tools", sign_in(None)).unwrap();
    views.set_screen(Some((15, 5)));
    assert!(!views.field_paste(CODE));
    views.handle_key_inner(KeyPress::char('x'), (15, 5));
    assert!(!views.is_writing());
    views.handle_key_inner(KeyPress::char('q'), (15, 5));
    assert!(!views.has_open(), "`q` closes, as the notice says");
}

#[test]
fn a_field_without_lines_below_it_keeps_the_keys_and_stays_in_sight() {
    let mut views = windows();
    let mut view = sign_in(None);
    view.lines = vec![view.lines[0].clone(); 60];
    view.field.as_mut().unwrap().at = None;
    views.open("tools", view).unwrap();
    press(&mut views, KeyCode::Tab);
    type_in(&mut views, "code");
    let (shown, cursor) = screen(&views);
    assert!(shown.contains("code") && cursor.is_some(), "{shown}");
}

#[test]
fn a_field_that_cannot_work_is_refused() {
    let refused = |change: fn(&mut View)| {
        let mut view = sign_in(None);
        change(&mut view);
        windows().open("tools", view).is_err()
    };
    assert!(!refused(|_| ()));
    assert!(refused(|view| view.field.as_mut().unwrap().at = Some(6)));
    assert!(refused(
        |view| view.field.as_mut().unwrap().label = "x".repeat(81)
    ));
    assert!(refused(|view| view.keys[0].key = "<Tab>".to_owned()));
}

/// The messages to plugins are printed in tests and could be logged.
#[test]
fn the_message_never_prints_the_text() {
    let mut views = windows();
    views.open("tools", sign_in(None)).unwrap();
    views.field_paste(CODE);
    press(&mut views, KeyCode::Enter);
    let printed = format!("{:?}", views.take_outgoing());
    assert!(
        printed.contains("Field") && !printed.contains("4/0"),
        "{printed}"
    );
}

#[test]
fn a_colon_closes_lists_but_no_window_that_asks_for_a_text() {
    let colon = KeyPress::char(':');
    let list = || View {
        field: None,
        ..sign_in(None)
    };
    let mut views = windows();
    views.open("tools", list()).unwrap();
    views.open("store", list()).unwrap();
    assert!(views.opens_command_line(colon));
    assert!(views.release_keys() && !views.has_open());
    assert_eq!(views.take_outgoing().len(), 2, "both plugins are told");

    views.open("tools", sign_in(None)).unwrap();
    assert!(!views.opens_command_line(colon));
    views.open("store", list()).unwrap();
    assert!(!views.release_keys());
    assert_eq!(views.owners().len(), 2);

    let mut own_key = list();
    own_key.keys[0].key = ":".to_owned();
    let mut views = windows();
    views.open("tools", own_key).unwrap();
    assert!(!views.opens_command_line(colon));
}
