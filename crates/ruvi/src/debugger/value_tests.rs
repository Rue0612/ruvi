//! The window with a value.

use std::time::{Duration, Instant};

use ruvi_core::coords::CharIdx;

use super::*;

const CURSOR: Option<(u16, u16)> = Some((1, 50));

fn on(rig: &mut Rig, text: &str) {
    let at = CODE.find(text).unwrap();
    rig.editor.set_cursor(CharIdx(at));
}

/// Shows the window as the next frame does.
fn update(rig: &mut Rig, now: Instant) -> bool {
    let screen = rig.host.get_mut::<DebugScreen>().unwrap();
    screen.show_value(&rig.editor, CURSOR, now)
}

fn drawn(rig: &mut Rig) -> String {
    update(rig, Instant::now());
    let mut grid = CellGrid::new(TERM.0, TERM.1);
    rig.screen().render(&mut grid, &UiTheme::default());
    let rows = (0..TERM.1).map(|row| grid.row_text(row).trim_end().to_owned());
    rows.collect::<Vec<_>>().join("\n")
}

fn parts(rig: &mut Rig) {
    let variables = vec![Variable {
        name: "x".to_owned(),
        value: "6".to_owned(),
        kind: None,
        variables_reference: 0,
    }];
    rig.screen().run.hear(News::Variables {
        reference: 4,
        variables,
    });
}

#[test]
fn shows_the_parts_of_the_variable_at_the_cursor() {
    let mut rig = Rig::stopped();
    on(&mut rig, "sum");
    rig.command(VALUE);
    assert!(rig.screen().has_focus());
    assert!(update(&mut rig, Instant::now()));
    parts(&mut rig);
    let text = drawn(&mut rig);
    assert!(text.contains("\u{258e} sum"), "{text}");
    assert!(text.contains("x = 6"), "{text}");
    assert!(!update(&mut rig, Instant::now()), "nothing new");
    // The variable itself, then the selected part.
    rig.key(KeyCode::Char('w'));
    let watched = |rig: &mut Rig, names: &[&str]| rig.screen().run.panel.is_watched(&path(names));
    assert!(watched(&mut rig, &["Local", "sum"]));
    assert!(!rig.screen().has_focus());
    rig.command(VALUE);
    update(&mut rig, Instant::now());
    rig.key(KeyCode::Char('j'));
    rig.key(KeyCode::Char('w'));
    assert!(watched(&mut rig, &["Local", "sum", "x"]));
}

#[test]
fn closes_when_the_cursor_moves_or_the_program_goes_on() {
    for goes_on in [false, true] {
        let mut rig = Rig::stopped();
        on(&mut rig, "sum");
        rig.command(VALUE);
        update(&mut rig, Instant::now());
        if goes_on {
            rig.screen().run.hear(News::Running);
        } else {
            on(&mut rig, "fn");
        }
        assert!(update(&mut rig, Instant::now()));
        assert!(!rig.screen().has_focus());
    }
}

#[test]
fn a_mouse_that_rests_on_a_variable_shows_its_value() {
    let mut rig = Rig::stopped();
    let (rects, _, _) = rig.editor.compute_tab_layout(TERM.0, TERM.1);
    let window = rects[0].rect;
    let options = &rig.editor.active_window().options;
    let text = window.col + ruvi_tui::ui::gutter_width(5, options);
    // `    let sum = a + b;`, on the second line.
    let (sum, blank) = ((window.row + 1, text + 8), (window.row + 1, text + 30));
    let mut hover = |at| {
        let screen = rig.host.get_mut::<DebugScreen>().unwrap();
        screen.hover(at, &rig.editor, TERM);
        let wait = screen.hover_wait(Instant::now());
        let later = Instant::now() + Duration::from_secs(1);
        let changed = screen.show_value(&rig.editor, CURSOR, later);
        (wait.is_some(), changed, screen.value.is_some())
    };
    assert_eq!(hover(blank), (false, false, false));
    assert_eq!(hover(sum), (true, true, true));
    let below = (sum.0 + 2, sum.1 + 3);
    assert_eq!(hover(below), (false, false, true), "over the window");
    assert_eq!(hover(blank), (false, true, false));
    assert!(!rig.screen().has_focus());
}
