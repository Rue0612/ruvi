use std::path::PathBuf;

use ruvi_core::editor::EditorState;
use ruvi_modal::{KeyModifiers, KeymapRegistry};
use ruvi_tui::ui::{MouseButton, MouseKind};

use super::*;
use crate::plugin::PluginHost;

const TERM: (u16, u16) = (100, 28);

struct Rig {
    host: PluginHost,
    editor: EditorState,
}

impl Rig {
    /// The form on the second line of `src/main.rs`, with `breakpoint` there.
    fn open(breakpoint: Option<Breakpoint>) -> Self {
        let mut editor = EditorState::new();
        let path = PathBuf::from("/p/src/main.rs");
        let id = editor.open_text("a\nb\nc\n", Some(path));
        editor.set_cursor(ruvi_core::coords::CharIdx(2));
        editor.set_breakpoint(id, 1, breakpoint);
        let mut host = PluginHost::new();
        host.register(plugin_spec());
        host.load(PLUGIN_NAME);
        host.get_mut::<BreakpointForm>().unwrap().open(&editor);
        Self { host, editor }
    }

    fn key(&mut self, code: KeyCode) -> Vec<HostRequest> {
        let key = KeyPress::new(code, KeyModifiers::NONE);
        self.host
            .handle_key(key, &self.editor, &KeymapRegistry::new(), TERM)
            .unwrap()
    }

    fn type_text(&mut self, text: &str) {
        for ch in text.chars() {
            assert_eq!(self.key(KeyCode::Char(ch)), []);
        }
    }

    fn screen(&self) -> String {
        let mut grid = CellGrid::new(TERM.0, TERM.1);
        self.host.render(&mut grid, &UiTheme::default());
        let rows = (0..TERM.1).map(|row| grid.row_text(row));
        rows.collect::<Vec<_>>().join("\n")
    }
}

fn saved(requests: &[HostRequest]) -> &Breakpoint {
    match requests {
        [
            HostRequest::SetBreakpoint {
                row: 1, breakpoint, ..
            },
        ] => breakpoint,
        other => panic!("not saved: {other:?}"),
    }
}

#[test]
fn enter_saves_what_was_typed_in_each_field() {
    let mut rig = Rig::open(None);
    rig.type_text("b == 3");
    rig.key(KeyCode::Tab);
    rig.type_text(">= 5");
    rig.key(KeyCode::Tab);
    rig.type_text("b={b}");
    let requests = rig.key(KeyCode::Enter);
    let expected = Breakpoint {
        condition: Some("b == 3".to_owned()),
        hits: Some(">= 5".to_owned()),
        message: Some("b={b}".to_owned()),
        waiting: false,
    };
    assert_eq!(saved(&requests), &expected);
    assert!(!rig.host.has_focus());
}

#[test]
fn the_form_shows_the_breakpoint_there_and_escape_keeps_it() {
    let mut rig = Rig::open(Some(Breakpoint {
        condition: Some("b == 3".to_owned()),
        ..Breakpoint::default()
    }));
    let screen = rig.screen();
    assert!(screen.contains("Breakpoint at main.rs:2"), "{screen}");
    assert!(screen.contains("b == 3"), "{screen}");
    assert!(screen.contains("(every time)"), "{screen}");
    assert!(screen.contains("This runs as code"), "{screen}");
    rig.type_text("0");
    assert_eq!(rig.key(KeyCode::Esc), []);
    assert!(!rig.host.has_focus());
}

#[test]
fn empty_fields_save_a_plain_breakpoint() {
    let mut rig = Rig::open(None);
    rig.type_text("  ");
    let requests = rig.key(KeyCode::Enter);
    assert_eq!(saved(&requests), &Breakpoint::default());
}

#[test]
fn hits_that_are_not_a_count_are_not_saved() {
    let mut rig = Rig::open(None);
    rig.key(KeyCode::Tab);
    rig.type_text("f()");
    assert_eq!(rig.key(KeyCode::Enter), []);
    assert!(rig.host.has_focus());
    let screen = rig.screen();
    assert!(screen.contains(HITS_ERROR), "{screen}");
}

#[test]
fn a_paste_goes_to_the_field_on_one_line() {
    let mut rig = Rig::open(None);
    assert!(rig.host.handle_paste("a ==\n3\n"));
    assert_eq!(
        saved(&rig.key(KeyCode::Enter)).condition.as_deref(),
        Some("a == 3")
    );
}

#[test]
fn a_click_chooses_the_field() {
    let mut rig = Rig::open(None);
    let block = block("Breakpoint at main.rs:3");
    let area = block.content(area(&block, TERM).unwrap());
    let click = MouseEvent {
        kind: MouseKind::Down(MouseButton::Left),
        column: area.col + 30,
        row: area.row + 2 * FIELD_STEP,
        modifiers: ruvi_tui::ui::KeyModifiers::default(),
    };
    rig.host
        .handle_mouse(click, &rig.editor, &KeymapRegistry::new(), TERM);
    rig.type_text("hi");
    let requests = rig.key(KeyCode::Enter);
    assert_eq!(saved(&requests).message.as_deref(), Some("hi"));
}

#[test]
fn a_small_screen_says_what_is_open() {
    let mut rig = Rig::open(None);
    let mut grid = CellGrid::new(30, 6);
    rig.host.render(&mut grid, &UiTheme::default());
    assert!(grid.row_text(0).contains("Breakpoint at"));
    rig.key(KeyCode::Esc);
    assert!(!rig.host.has_focus());
}
