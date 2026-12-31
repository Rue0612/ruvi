use ruvi_modal::KeyModifiers;
use ruvi_protocols::plugin::{Span, Style, ViewCopy, ViewField, ViewKey};
use ruvi_tui::ui::{
    CellGrid, KeyModifiers as UiModifiers, MouseButton, MouseEvent, MouseKind, UiTheme,
};

use super::super::{Outgoing, ViewSizes};
use super::*;
use crate::plugin::Plugin as _;

const TERM: (u16, u16) = (60, 30);
/// Longer than the window is wide.
const ADDRESS: &str = "https://accounts.example.com/o/oauth2/auth?client_id=1234567890&scope=openid&state=abcdefghijklmnopqrstuvwxyzZ";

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

fn line(text: &str) -> Vec<Span> {
    vec![Span {
        text: text.to_owned(),
        ..Span::default()
    }]
}

/// A heading, the address, then two choices, the first of which copies it.
fn sign_in() -> View {
    View {
        lines: ["Sign in", ADDRESS, "", "Copy the address", "Cancel"]
            .map(line)
            .to_vec(),
        list: true,
        selectable: Some(vec![3, 4]),
        keys: vec![ViewKey {
            key: "<CR>".to_owned(),
            action: "choose".to_owned(),
            desc: "choose".to_owned(),
            ..ViewKey::default()
        }],
        copy: Some(ViewCopy {
            text: 1,
            choice: Some(3),
        }),
        ..View::default()
    }
}

fn press(views: &mut PluginViews, code: KeyCode) {
    views.handle_key_inner(KeyPress::new(code, KeyModifiers::NONE), TERM);
}

/// The text that is copied, if any.
fn taken(views: &mut PluginViews) -> Option<String> {
    match views.to_copy.take() {
        Some(HostRequest::Copy(text)) => Some(text),
        _ => None,
    }
}

fn drawn(views: &PluginViews) -> CellGrid {
    let mut grid = CellGrid::new(TERM.0, TERM.1);
    views.render(&mut grid, &UiTheme::default());
    grid
}

/// The first cell where `needle` is drawn.
fn find(grid: &CellGrid, needle: &str) -> (u16, u16) {
    (0..TERM.1)
        .find_map(|row| {
            let text = grid.row_text(row);
            let col = text[..text.find(needle)?].chars().count();
            Some((row, u16::try_from(col).unwrap()))
        })
        .unwrap_or_else(|| panic!("{needle} is not on the screen"))
}

fn click(views: &mut PluginViews, needle: &str) -> bool {
    let (row, column) = find(&drawn(views), needle);
    let mouse = MouseEvent {
        kind: MouseKind::Down(MouseButton::Left),
        column,
        row,
        modifiers: UiModifiers::NONE,
    };
    views.click(mouse, TERM)
}

/// Whether the start and the end of the address show as selected.
fn selected(views: &PluginViews) -> [bool; 2] {
    let grid = drawn(views);
    let bg = UiTheme::default().visual_bg;
    ["https://", "Z"].map(|part| {
        let (row, col) = find(&grid, part);
        grid.get(row, col).is_some_and(|cell| cell.bg == bg)
    })
}

#[test]
fn the_choice_copies_the_whole_address_and_still_reaches_the_plugin() {
    let mut views = windows();
    views.open("p", sign_in()).unwrap();
    press(&mut views, KeyCode::Enter);
    assert_eq!(taken(&mut views).as_deref(), Some(ADDRESS));
    let sent = views.take_outgoing();
    assert!(
        matches!(&sent[..], [Outgoing::Key { params, .. }] if params.line == Some(3)),
        "{sent:?}"
    );
    assert_eq!(selected(&views), [true, true], "all of it");

    press(&mut views, KeyCode::Down);
    assert_eq!(selected(&views), [false, false]);
    press(&mut views, KeyCode::Enter);
    assert_eq!(taken(&mut views), None, "the other choice copies nothing");
}

#[test]
fn a_click_copies_the_whole_address() {
    let mut views = windows();
    views.open("p", sign_in()).unwrap();
    assert!(click(&mut views, "https://"));
    assert_eq!(taken(&mut views).as_deref(), Some(ADDRESS));
    assert_eq!(views.take_outgoing(), [], "the plugin isn't told");
    assert_eq!(selected(&views), [true, true]);

    assert!(click(&mut views, "Cancel"));
    assert_eq!((taken(&mut views), selected(&views)), (None, [false; 2]));
    assert!(click(&mut views, "Copy the address"));
    assert_eq!(taken(&mut views).as_deref(), Some(ADDRESS));
}

#[test]
fn y_copies_without_a_choice_and_types_in_a_field() {
    let mut views = windows();
    let mut view = sign_in();
    view.copy = Some(ViewCopy {
        text: 1,
        choice: None,
    });
    view.field = Some(ViewField {
        label: "Code".to_owned(),
        at: Some(3),
        ..ViewField::default()
    });
    views.open("p", view).unwrap();
    press(&mut views, KeyCode::Char('y'));
    assert_eq!(taken(&mut views), None, "it is typed");
    press(&mut views, KeyCode::Tab);
    press(&mut views, KeyCode::Char('y'));
    assert_eq!(taken(&mut views).as_deref(), Some(ADDRESS));
    assert_eq!(views.take_outgoing(), []);
}

#[test]
fn nothing_the_plugin_sends_copies_by_itself() {
    let mut views = windows();
    let id = views.open("p", sign_in()).unwrap();
    views.update("p", id, sign_in()).unwrap();
    views.close("p", id).unwrap();
    assert_eq!(taken(&mut views), None);
}

#[test]
fn an_update_keeps_the_mark_only_on_the_same_text() {
    let mut views = windows();
    let id = views.open("p", sign_in()).unwrap();
    press(&mut views, KeyCode::Char('y'));
    views.update("p", id, sign_in()).unwrap();
    assert_eq!(selected(&views), [true, true]);
    let mut other = sign_in();
    other.lines[1] = line(&ADDRESS.replace("example", "examples"));
    views.update("p", id, other).unwrap();
    assert_eq!(selected(&views), [false, false]);
}

#[test]
fn the_plugin_cannot_hide_the_text() {
    let mut views = windows();
    let mut view = sign_in();
    view.lines[1][0].style = Style::Background;
    view.lines[1][0].bg = Some(Style::Background);
    views.open("p", view).unwrap();
    let grid = drawn(&views);
    let (row, col) = find(&grid, "https://");
    let cell = grid.get(row, col).unwrap();
    let theme = UiTheme::default();
    assert_ne!(cell.fg, cell.bg);
    assert_eq!(cell.bg, theme.block_bg());
}

#[test]
fn a_text_that_is_not_on_the_screen_is_not_copied() {
    let mut views = windows();
    views.open("p", sign_in()).unwrap();
    let tiny = (10, 4);
    let key = |code| KeyPress::new(code, KeyModifiers::NONE);
    for code in [KeyCode::Char('y'), KeyCode::Enter] {
        views.handle_key_inner(key(code), tiny);
        assert_eq!(taken(&mut views), None);
    }

    // In a window it fits in, but far above the choice for it.
    let mut view = sign_in();
    view.lines.splice(2..3, vec![line(""); 100]);
    view.selectable = None;
    view.cursor = Some(102);
    view.copy = Some(ViewCopy {
        text: 1,
        choice: Some(102),
    });
    views.open("p", view).unwrap();
    for code in [KeyCode::Char('y'), KeyCode::Enter] {
        press(&mut views, code);
        let said = views.to_copy.take();
        assert_eq!(said, Some(HostRequest::Message(OUT_OF_SIGHT.to_owned())));
    }
    press(&mut views, KeyCode::Char('g'));
    press(&mut views, KeyCode::Char('y'));
    assert_eq!(taken(&mut views).as_deref(), Some(ADDRESS));
}

#[test]
fn a_copy_that_could_surprise_is_refused() {
    let with = |text: &str| {
        let mut view = sign_in();
        view.lines[1] = line(text);
        view
    };
    let long = "a".repeat(MAX_COPY_CHARS + 1);
    for (view, reason) in [
        (with("curl x\nrm y"), "control or invisible"),
        (with("a\u{1b}[31mb"), "control or invisible"),
        (with("a\u{202e}b"), "control or invisible"),
        (with("  "), "empty"),
        (with(&long), "at most 4096"),
    ] {
        let err = windows().open("p", view).unwrap_err();
        assert!(err.contains(reason), "{err}");
    }
    for (text, choice, reason) in [
        (9, None, "not a line of the view"),
        (1, Some(0), "not a line of the list"),
        (3, Some(3), "not a line of the list"),
    ] {
        let mut view = sign_in();
        view.copy = Some(ViewCopy { text, choice });
        let err = windows().open("p", view).unwrap_err();
        assert!(err.contains(reason), "{err}");
    }
    let mut view = sign_in();
    view.keys[0].key = "y".to_owned();
    let err = windows().open("p", view).unwrap_err();
    assert!(err.contains("already uses `y`"), "{err}");
}
