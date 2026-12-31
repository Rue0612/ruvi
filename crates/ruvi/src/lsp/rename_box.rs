//! The box where the user types the new name of a symbol (`grn`), at the name
//! it changes. `Enter` runs what `:lsprename {name}` runs.

use std::cell::Cell;

use ruvi_core::coords::CharIdx;
use ruvi_core::editor::{BufferId, EditorState};
use ruvi_core::layout::Rect;
use ruvi_core::text_input::TextInput;
use ruvi_core::visible_text::visible_width;
use ruvi_modal::{Action, CommandId, KeyPress, LSP_RENAME_TO_PREFIX, word_under_cursor};
use ruvi_tui::ui::docked_input::{DockedInputView, field_text, render_field};
use ruvi_tui::ui::{
    Block, CellGrid, CursorShape, MouseButton, MouseEvent, MouseKind, UiTheme, draw_block,
    render_compact_fallback, tint_bar,
};

use crate::app::mouse::rect_contains;
use crate::external_plugins::{InputKey, input_key};
use crate::plugin::{HostRequest, LoadOn, Plugin, PluginContext, PluginHost, PluginSpec};

const PLUGIN_NAME: &str = "rename";
const TITLE: &str = "Rename";
const PLACEHOLDER: &str = "new name";
const FIELD_COLS: usize = 40;
/// Longest name the box takes, in characters.
const MAX_NAME_CHARS: usize = 256;
const BLOCK: Block<'static> = Block {
    role: None,
    title: TITLE,
    beside: "",
    keys: &[("Enter", "rename"), ("Esc", "cancel")],
    airy: true,
};
const NO_NAME: &str = "No identifier under the cursor";
const MOVED: &str = "The text changed while you typed. Nothing was renamed";

/// The name being changed.
struct Open {
    field: TextInput,
    /// Where the name is, and the name, to notice when it is no longer there.
    at: (BufferId, CharIdx),
    name: String,
    /// Columns from the start of the name to the cursor.
    into_name: u16,
    /// The cursor in the text on the screen, as (row, column).
    text_cursor: Cell<Option<(u16, u16)>>,
    /// The row of the field, as last drawn.
    drawn: Cell<Option<Rect>>,
}

#[derive(Default)]
pub(crate) struct RenameBox {
    open: Option<Open>,
}

pub(crate) fn plugin_spec() -> PluginSpec {
    PluginSpec {
        name: PLUGIN_NAME,
        load_on: LoadOn::Lazy,
        events: &[],
        command_prefix: None,
        factory: Box::new(|| Box::<RenameBox>::default()),
    }
}

/// Opens the box for the name at the cursor, or says why it can't.
pub(super) fn open(editor: &EditorState, plugins: &mut PluginHost) -> Option<String> {
    let Some(open) = Open::at_cursor(editor) else {
        return Some(NO_NAME.to_owned());
    };
    plugins.load(PLUGIN_NAME);
    plugins.get_mut::<RenameBox>()?.open = Some(open);
    None
}

/// Where the cursor is, and the name there.
fn name_at_cursor(editor: &EditorState) -> Option<((BufferId, CharIdx), String)> {
    let name = word_under_cursor(editor.active_buffer(), editor.cursor())?;
    Some(((editor.active_buffer_id(), editor.cursor()), name))
}

impl Open {
    fn at_cursor(editor: &EditorState) -> Option<Self> {
        let (at, name) = name_at_cursor(editor)?;
        let mut field = TextInput::default();
        field.insert_line(&name, MAX_NAME_CHARS);
        let (row, byte) = editor.cursor_row_byte_col();
        let line = editor.active_buffer().rope().line(row.0).to_string();
        let before = line.get(..byte).unwrap_or_default();
        let is_name = |ch: char| ch.is_alphanumeric() || ch == '_';
        let start = before.trim_end_matches(is_name).len();
        Some(Self {
            field,
            at,
            name,
            into_name: u16::try_from(visible_width(&before[start..])).unwrap_or(0),
            text_cursor: Cell::new(None),
            drawn: Cell::new(None),
        })
    }

    /// Where the box goes: under the name, over it when there is no room, and
    /// further left at the edge. `None` on a screen too small for it.
    fn area(&self, grid: &CellGrid) -> Option<Rect> {
        let (width, height) = BLOCK.size(FIELD_COLS, 1);
        let last_col = grid.width().checked_sub(width)?;
        let last_row = grid.height().checked_sub(height)?;
        let (row, col) = self
            .text_cursor
            .get()
            .unwrap_or((last_row / 2, last_col / 2));
        let row = if row < last_row {
            row + 1
        } else {
            row.checked_sub(height)?
        };
        Some(Rect {
            row,
            col: col.saturating_sub(self.into_name).min(last_col),
            width,
            height,
        })
    }

    fn click(&mut self, (row, col): (u16, u16)) -> bool {
        let Some(area) = self
            .drawn
            .get()
            .filter(|area| rect_contains(*area, col, row))
        else {
            return false;
        };
        let text = field_text(area);
        // A name longer than the field shows only the part with the cursor.
        if self.field.layout(usize::from(text.width)).rows.len() > 1 {
            return false;
        }
        self.field.home();
        let wanted = usize::from(col.saturating_sub(text.col));
        while self.field.layout(usize::from(text.width)).cursor.1 < wanted {
            let before = self.field.cursor();
            self.field.right();
            if self.field.cursor() == before {
                break;
            }
        }
        true
    }
}

impl RenameBox {
    /// Says where the cursor is in the text, before the box is drawn: the
    /// box then opens at the name.
    pub(crate) fn open_at(&self, cursor: Option<(u16, u16)>) {
        if let Some(open) = &self.open {
            open.text_cursor.set(cursor);
        }
    }

    fn submit(&mut self, cx: &mut PluginContext<'_>) {
        let Some(open) = self.open.take() else {
            return;
        };
        let new_name = open.field.text().trim();
        if new_name.is_empty() || new_name == open.name {
            return;
        }
        let still = name_at_cursor(cx.editor).is_some_and(|now| now == (open.at, open.name));
        cx.request(if still {
            let id = format!("{LSP_RENAME_TO_PREFIX}{new_name}");
            HostRequest::Run(Action::Custom(CommandId::new(id)))
        } else {
            HostRequest::Message(MOVED.to_owned())
        });
    }
}

impl Plugin for RenameBox {
    fn name(&self) -> &'static str {
        PLUGIN_NAME
    }

    fn has_focus(&self) -> bool {
        self.open.is_some()
    }

    fn handle_key(&mut self, key: KeyPress, cx: &mut PluginContext<'_>) {
        let Some(open) = &mut self.open else {
            return;
        };
        match input_key(key) {
            InputKey::Submit => self.submit(cx),
            InputKey::Leave => self.open = None,
            InputKey::Move(edit) | InputKey::Edit(edit) => edit(&mut open.field),
            InputKey::Insert('\n') | InputKey::Ignore => {}
            InputKey::Insert(ch) => {
                let text = ch.encode_utf8(&mut [0; 4]).to_owned();
                open.field.insert_line(&text, MAX_NAME_CHARS);
            }
        }
    }

    fn handle_paste(&mut self, text: &str) -> bool {
        let Some(open) = &mut self.open else {
            return false;
        };
        open.field.insert_line(text.trim(), MAX_NAME_CHARS);
        true
    }

    fn handle_mouse(&mut self, mouse: MouseEvent, _cx: &mut PluginContext<'_>) -> bool {
        let pressed = mouse.kind == MouseKind::Down(MouseButton::Left);
        let open = self.open.as_mut().filter(|_| pressed);
        open.is_some_and(|open| open.click((mouse.row, mouse.column)))
    }

    fn render(&self, grid: &mut CellGrid, theme: &UiTheme) {
        let Some(open) = &self.open else {
            return;
        };
        let Some(area) = open.area(grid) else {
            open.drawn.set(None);
            return render_compact_fallback(grid, TITLE, open.field.text(), theme);
        };
        let inner = draw_block(grid, area, &BLOCK, theme);
        tint_bar(grid, area, theme.float_border_fg, theme);
        let view = DockedInputView {
            subject: None,
            prompt: "",
            placeholder: PLACEHOLDER,
            input: &open.field,
            focused: true,
            notes: &[],
            warnings: &[],
        };
        let cursor = render_field(&view, inner, grid, theme);
        open.drawn.set(Some(inner));
        grid.set_cursor(cursor, CursorShape::Bar);
    }
}

#[cfg(test)]
#[path = "rename_box_tests.rs"]
mod tests;
