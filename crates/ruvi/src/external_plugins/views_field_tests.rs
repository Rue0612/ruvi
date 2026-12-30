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

fn overflowing_field_view(lines: usize) -> View {
    let line = |idx: usize| {
        vec![Span {
            text: format!("instruction {idx}"),
            ..Span::default()
        }]
    };
    View {
        lines: (0..lines).map(line).collect(),
        list: false,
        field: Some(ViewField {
            label: "API key".to_owned(),
            mask: None,
            at: None,
        }),
        ..View::default()
    }
}

#[test]
fn draw_row_renders_high_contrast_prefix_underline_and_no_color_cues() {
    let view_field = ViewField {
        label: "Code".to_owned(),
        mask: None,
        at: None,
    };
    let mut field = Field::default();
    let theme = UiTheme::default();
    let mut grid = CellGrid::new(40, 4);
    field.draw_row(&view_field, 1, (1, 2), 20, &mut grid, &theme);

    let prefix_cell = grid.get(1, 3).expect("focused prefix cell");
    assert_eq!(grid.resolve_grapheme(&prefix_cell.grapheme), ">");
    assert_eq!(prefix_cell.fg, theme.float_border_fg);
    assert!(prefix_cell.modifiers.contains(CellModifiers::BOLD));
    assert_eq!(grid.cursor_pos(), Some((1, 5)));
    assert_eq!(grid.cursor_shape(), CursorShape::Bar);

    for c in 5..21 {
        let cell = grid.get(1, c).expect("editable cell");
        assert!(
            cell.modifiers.contains(CellModifiers::UNDERLINE),
            "empty focused cell at col {c} must be underlined"
        );
    }

    // Unfocused empty field keeps the bar prefix and underline cue.
    field.focus(false);
    let mut unfocused = CellGrid::new(40, 4);
    field.draw_row(&view_field, 1, (1, 2), 20, &mut unfocused, &theme);
    let bar_cell = unfocused.get(1, 3).expect("unfocused prefix cell");
    assert_eq!(unfocused.resolve_grapheme(&bar_cell.grapheme), "\u{258e}");
    assert_eq!(bar_cell.fg, theme.float_border_fg);
    assert!(!bar_cell.modifiers.contains(CellModifiers::BOLD));
    assert_eq!(unfocused.cursor_pos(), None);
    for c in 5..21 {
        assert!(
            unfocused
                .get(1, c)
                .expect("unfocused editable cell")
                .modifiers
                .contains(CellModifiers::UNDERLINE)
        );
    }

    // Under NO_COLOR, both the prefix glyph and underline/bold SGR survive.
    let no_color = UiTheme {
        no_color: true,
        ..UiTheme::default()
    };
    let mut nc_grid = CellGrid::new(40, 4);
    field.focus(true);
    field.draw_row(&view_field, 1, (1, 2), 20, &mut nc_grid, &no_color);
    assert_eq!(
        nc_grid.resolve_grapheme(&nc_grid.get(1, 3).unwrap().grapheme),
        ">"
    );
    assert!(
        nc_grid
            .get(1, 3)
            .unwrap()
            .modifiers
            .contains(CellModifiers::BOLD)
    );
    assert!(
        nc_grid
            .get(1, 5)
            .unwrap()
            .modifiers
            .contains(CellModifiers::UNDERLINE)
    );
    let mut serializer = ruvi_tui::tui::terminal::FrameSerializer::with_no_color(true);
    let serialized = String::from_utf8_lossy(serializer.serialize(&nc_grid)).into_owned();
    assert!(serialized.contains('>'), "prefix glyph in NO_COLOR output");
    assert!(serialized.contains(";1") || serialized.contains("\x1b[1"));
    assert!(serialized.contains(";4") || serialized.contains("\x1b[4"));

    // Narrow widths never underflow or panic.
    for cols in 0..=6 {
        let mut tiny = CellGrid::new(20, 4);
        field.draw_row(&view_field, 1, (1, 0), cols, &mut tiny, &theme);
    }
}

#[test]
fn overflowing_choiceless_field_scrolls_with_keys_and_wheel_and_typing_snaps_back() {
    let mut views = windows();
    views.open("tools", overflowing_field_view(60)).unwrap();

    type_in(&mut views, "secret");
    let (initial, cursor) = screen(&views);
    assert!(initial.contains("secret"), "field is visible initially");
    assert!(cursor.is_some(), "bar cursor is in the field");
    assert!(
        !initial.contains("instruction 0\n") && !initial.contains("instruction 0 "),
        "top instruction starts off screen"
    );

    // Up scrolls by 1 row from the field's shown_scroll, moving the input row off screen.
    press(&mut views, KeyCode::Up);
    let (after_up, cursor_up) = screen(&views);
    assert_eq!(cursor_up, None, "cursor omitted when field scrolls out");
    assert!(
        !after_up.contains("secret"),
        "input row scrolled below viewport"
    );

    // PageUp reaches the top instructions while keeping draft text intact.
    for _ in 0..6 {
        press(&mut views, KeyCode::PageUp);
    }
    let (at_top, cursor_top) = screen(&views);
    assert!(at_top.contains("instruction 0"), "reached top:\n{at_top}");
    assert_eq!(cursor_top, None);

    // PageDown and Down scroll back down.
    press(&mut views, KeyCode::PageDown);
    press(&mut views, KeyCode::Down);
    let (mid, _) = screen(&views);
    assert!(!mid.contains("instruction 0"), "scrolled down from top");

    // Mouse wheel (via move_by) scrolls up and stays scrolled on render.
    views.move_by(-3, TERM);
    let (after_wheel, _) = screen(&views);
    assert_ne!(after_wheel, mid, "wheel scroll persists across renders");

    // Typing snaps back to the field without losing the draft text.
    type_in(&mut views, "!");
    let (snapped, cursor_back) = screen(&views);
    assert!(snapped.contains("secret!"), "draft kept:\n{snapped}");
    assert!(cursor_back.is_some(), "cursor restored on typing");

    // Ctrl-u still clears the field text instead of scrolling.
    views.handle_key_inner(
        KeyPress::new(KeyCode::Char('u'), ruvi_modal::KeyModifiers::CTRL),
        TERM,
    );
    let (cleared, cursor_cleared) = screen(&views);
    assert!(!cleared.contains("secret!"), "Ctrl-u clears draft text");
    assert!(cursor_cleared.is_some(), "Ctrl-u keeps focus on field");

    // Paste also snaps back to the field after scrolling away.
    press(&mut views, KeyCode::PageUp);
    assert_eq!(screen(&views).1, None);
    assert!(views.field_paste("pasted"));
    let (pasted, cursor_pasted) = screen(&views);
    assert!(pasted.contains("pasted"));
    assert!(cursor_pasted.is_some());
}
