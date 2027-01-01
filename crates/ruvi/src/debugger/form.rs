//! The form that sets when a breakpoint stops.
//!
//! The only place a condition or a message comes from: both run as code
//! inside the debugger (decision 0059), so nothing but the keys and the paste
//! of the user fills these fields.

use ruvi_core::breakpoints::{Breakpoint, is_hit_count};
use ruvi_core::editor::{BufferId, EditorState};
use ruvi_core::layout::Rect;
use ruvi_core::text_input::TextInput;
use ruvi_modal::{KeyCode, KeyPress};
use ruvi_tui::ui::{Block, CellGrid, KeyHint, MouseButton, MouseEvent, MouseKind, UiTheme};

use crate::external_plugins::{InputKey, input_key};
use crate::plugin::{HostRequest, LoadOn, Plugin, PluginContext, PluginSpec};

#[path = "form_draw.rs"]
pub(super) mod draw;

/// Name of the plugin.
pub const PLUGIN_NAME: &str = "breakpoint_form";

const FIELDS: usize = 3;
/// Index of the field for a number of hits.
const HITS: usize = 1;
const HITS_ERROR: &str = "A number, or one after >=, >, ==, <, <= or %, as in % 10";

/// Size of what the window holds.
const CONTENT_COLS: usize = 68;
const CONTENT_ROWS: usize = 9;
/// Rows from one field to the next; the first is at the top.
const FIELD_STEP: u16 = 2;
const KEYS: &[KeyHint<'static>] = &[("Tab", "next field"), ("Enter", "save"), ("Esc", "cancel")];

/// Lifecycle spec: created the first time it opens.
#[must_use]
pub fn plugin_spec() -> PluginSpec {
    PluginSpec {
        name: PLUGIN_NAME,
        load_on: LoadOn::Lazy,
        events: &[],
        command_prefix: None,
        factory: Box::new(|| Box::new(BreakpointForm::default())),
    }
}

/// What the open form edits.
struct Open {
    buffer: BufferId,
    row: usize,
    /// `Breakpoint at main.rs:3`.
    title: String,
    fields: [TextInput; FIELDS],
    /// The field that takes the keys.
    current: usize,
    /// Why it was not saved.
    error: Option<&'static str>,
}

/// The form.
#[derive(Default)]
pub struct BreakpointForm(Option<Open>);

const fn block(title: &str) -> Block<'_> {
    Block {
        role: None,
        title,
        beside: "",
        keys: KEYS,
        airy: true,
    }
}

/// Where the window goes on a screen of `(cols, rows)`; `None` when it does
/// not fit.
fn area(block: &Block<'_>, (cols, rows): (u16, u16)) -> Option<Rect> {
    let (width, height) = block.size(CONTENT_COLS, CONTENT_ROWS);
    Some(Rect {
        row: rows.checked_sub(height)? / 2,
        col: cols.checked_sub(width)? / 2,
        width,
        height,
    })
}

impl BreakpointForm {
    /// Opens on the cursor's line, with the breakpoint already there.
    pub(crate) fn open(&mut self, editor: &EditorState) {
        let path = editor.active_buffer().path();
        let name = path.and_then(|p| p.file_name()).unwrap_or_default();
        let row = editor.cursor_row_byte_col().0.0;
        let now = editor.breakpoint_at_cursor().cloned().unwrap_or_default();
        let fields = [now.condition, now.hits, now.message].map(|text| {
            let mut field = TextInput::default();
            field.insert(&text.unwrap_or_default());
            field
        });
        self.0 = Some(Open {
            buffer: editor.active_buffer_id(),
            row,
            title: format!("Breakpoint at {}:{}", name.to_string_lossy(), row + 1),
            fields,
            current: 0,
            error: None,
        });
    }

    fn save(&mut self, cx: &mut PluginContext<'_>) {
        let Some(open) = self.0.as_mut() else {
            return;
        };
        let [condition, hits, message] = open.fields.each_ref().map(|field| {
            let text = field.text().trim();
            (!text.is_empty()).then(|| text.to_owned())
        });
        if hits.as_deref().is_some_and(|hits| !is_hit_count(hits)) {
            open.current = HITS;
            open.error = Some(HITS_ERROR);
            return;
        }
        cx.request(HostRequest::SetBreakpoint {
            buffer: open.buffer,
            row: open.row,
            breakpoint: Breakpoint {
                condition,
                hits,
                message,
                waiting: false,
            },
        });
        self.0 = None;
    }
}

impl Plugin for BreakpointForm {
    fn name(&self) -> &'static str {
        PLUGIN_NAME
    }

    fn has_focus(&self) -> bool {
        self.0.is_some()
    }

    fn handle_key(&mut self, key: KeyPress, cx: &mut PluginContext<'_>) {
        let Some(open) = self.0.as_mut() else {
            return;
        };
        let field = &mut open.fields[open.current];
        match key.code {
            KeyCode::Tab | KeyCode::Down => open.current = (open.current + 1) % FIELDS,
            KeyCode::BackTab | KeyCode::Up => open.current = (open.current + FIELDS - 1) % FIELDS,
            _ => match input_key(key) {
                InputKey::Submit => self.save(cx),
                InputKey::Leave => self.0 = None,
                InputKey::Move(edit) | InputKey::Edit(edit) => {
                    edit(field);
                    open.error = None;
                }
                InputKey::Insert('\n') | InputKey::Ignore => {}
                InputKey::Insert(ch) => {
                    field.insert(ch.encode_utf8(&mut [0; 4]));
                    open.error = None;
                }
            },
        }
    }

    fn handle_paste(&mut self, text: &str) -> bool {
        let Some(open) = self.0.as_mut() else {
            return false;
        };
        let line = text.lines().map(str::trim).collect::<Vec<_>>().join(" ");
        open.fields[open.current].insert(line.trim_end());
        open.error = None;
        true
    }

    fn handle_mouse(&mut self, mouse: MouseEvent, cx: &mut PluginContext<'_>) -> bool {
        let Some(open) = self.0.as_mut() else {
            return false;
        };
        let block = block(&open.title);
        let Some(area) = area(&block, cx.term_size) else {
            return false;
        };
        let first = block.content(area).row;
        let left = mouse.kind == MouseKind::Down(MouseButton::Left);
        let inside = (area.col..area.col + area.width).contains(&mouse.column);
        let clicked = (0..FIELDS).zip((first..).step_by(FIELD_STEP.into()));
        let clicked = clicked.into_iter().find(|&(_, row)| row == mouse.row);
        match clicked {
            Some((field, _)) if left && inside => {
                open.current = field;
                true
            }
            _ => false,
        }
    }

    fn render(&self, grid: &mut CellGrid, theme: &UiTheme) {
        if let Some(open) = &self.0 {
            draw::draw(open, grid, theme);
        }
    }
}

#[cfg(test)]
#[path = "form_tests.rs"]
mod tests;
