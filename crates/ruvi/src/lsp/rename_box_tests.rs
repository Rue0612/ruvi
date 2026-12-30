use ruvi_modal::{KeyCode, KeyModifiers, KeymapRegistry};

use super::*;

const SCREEN: (u16, u16) = (80, 24);
/// Where the test puts the cursor on the screen: on the `n` of `counter`.
const CURSOR: (u16, u16) = (3, 14);

struct Rig {
    host: PluginHost,
    editor: EditorState,
    registry: KeymapRegistry,
}

impl Rig {
    fn new() -> Self {
        let mut editor = EditorState::new();
        editor.open_text("let counter = 1;\n", None);
        editor.set_cursor(CharIdx(7));
        let mut host = PluginHost::new();
        host.register(plugin_spec());
        assert_eq!(open(&editor, &mut host), None);
        Self {
            host,
            editor,
            registry: KeymapRegistry::new(),
        }
    }

    fn press(&mut self, code: KeyCode) -> Vec<HostRequest> {
        let key = KeyPress::new(code, KeyModifiers::NONE);
        self.host
            .handle_key(key, &self.editor, &self.registry, SCREEN)
            .unwrap()
    }

    fn type_name(&mut self, name: &str) {
        for _ in 0.."counter".len() {
            self.press(KeyCode::Backspace);
        }
        for ch in name.chars() {
            self.press(KeyCode::Char(ch));
        }
    }

    fn draw(&self, (cols, rows): (u16, u16), cursor: (u16, u16)) -> CellGrid {
        let mut grid = CellGrid::new(cols, rows);
        grid.set_cursor(Some(cursor), CursorShape::Block);
        let theme = UiTheme::default();
        crate::app::plugin_ui::draw_layers(None, &self.host, &self.editor, &mut grid, &theme);
        grid
    }
}

/// Where `text` is on `grid`, as (row, column).
fn find(grid: &CellGrid, text: &str) -> Option<(u16, u16)> {
    (0..grid.height()).find_map(|row| {
        let cells: Vec<String> = (0..grid.width())
            .map(|col| {
                grid.resolve_grapheme(&grid.get(row, col).unwrap().grapheme)
                    .to_string()
            })
            .collect();
        let at = cells.concat().find(text)?;
        let mut bytes = 0;
        let col = cells.iter().position(|cell| {
            bytes += cell.len();
            bytes > at
        })?;
        Some((row, u16::try_from(col).unwrap()))
    })
}

#[test]
fn enter_renames_to_the_typed_name() {
    let mut rig = Rig::new();
    rig.type_name("total");
    let requests = rig.press(KeyCode::Enter);
    let id = CommandId::new("lsp.rename_to total");
    assert_eq!(requests, [HostRequest::Run(Action::Custom(id))]);
    assert!(!rig.host.has_focus());
}

#[test]
fn esc_the_same_name_and_no_name_rename_nothing() {
    let mut rig = Rig::new();
    assert_eq!(rig.press(KeyCode::Esc), []);
    assert!(!rig.host.has_focus());

    let mut rig = Rig::new();
    assert_eq!(rig.press(KeyCode::Enter), []);

    let mut rig = Rig::new();
    rig.type_name("  ");
    assert_eq!(rig.press(KeyCode::Enter), []);
}

/// An agent or a language server can change the text while the box is open.
#[test]
fn a_name_that_is_no_longer_there_is_not_renamed() {
    let mut rig = Rig::new();
    rig.type_name("total");
    rig.editor.open_text("let another = 1;\n", None);
    let requests = rig.press(KeyCode::Enter);
    assert_eq!(requests, [HostRequest::Message(MOVED.to_owned())]);
}

#[test]
fn a_cursor_on_no_name_opens_no_box() {
    let mut editor = EditorState::new();
    editor.open_text("\n", None);
    let mut host = PluginHost::new();
    host.register(plugin_spec());
    assert_eq!(open(&editor, &mut host).as_deref(), Some(NO_NAME));
    assert!(!host.has_focus());
}

#[test]
fn the_box_opens_under_the_start_of_the_name() {
    let grid = Rig::new().draw(SCREEN, CURSOR);
    // The name starts three columns before the cursor.
    let (row, col) = (CURSOR.0 + 1, CURSOR.1 - 3);
    assert_eq!(find(&grid, "\u{258e}"), Some((row, col)));
    assert_eq!(find(&grid, "Rename"), Some((row + 1, col + 2)));
    let field = find(&grid, "counter").unwrap();
    assert_eq!(field, (row + 3, col + 3));
    assert_eq!(grid.cursor_pos(), Some((field.0, field.1 + 7)));
}

#[test]
fn the_box_goes_over_the_name_and_left_at_the_edges() {
    let grid = Rig::new().draw(SCREEN, (22, 78));
    let (_, height) = BLOCK.size(FIELD_COLS, 1);
    let (width, _) = BLOCK.size(FIELD_COLS, 1);
    assert_eq!(find(&grid, "\u{258e}"), Some((22 - height, 80 - width)));
}

#[test]
fn a_tiny_screen_still_shows_the_name() {
    let grid = Rig::new().draw((20, 3), (0, 0));
    assert!(find(&grid, "counter").is_some());
}

#[test]
fn a_click_puts_the_cursor_there() {
    let mut rig = Rig::new();
    let grid = rig.draw(SCREEN, CURSOR);
    let (row, col) = find(&grid, "counter").unwrap();
    let click = MouseEvent {
        kind: MouseKind::Down(MouseButton::Left),
        row,
        column: col + 5,
        modifiers: ruvi_tui::ui::KeyModifiers::NONE,
    };
    rig.host
        .handle_mouse(click, &rig.editor, &rig.registry, SCREEN);
    let grid = rig.draw(SCREEN, CURSOR);
    assert_eq!(grid.cursor_pos(), Some((row, col + 5)));
}
