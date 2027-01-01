//! Terminal-agnostic UI primitives, cell grid, sanitizer, and viewport renderer.

mod beside;
mod block;
mod block_row;
mod cell_modifiers;
pub mod chat;
pub mod chat_card;
pub mod chat_task;
mod context_menu;
mod dialog;
pub mod docked_input;
pub mod docked_subject;
mod file_text;
pub mod flow;
pub mod frontend;
mod git_mark;
pub mod grid;
pub mod icons;
mod inline_text;
mod overlays;
mod pending_badge;
pub mod pull_list;
pub mod render;
pub mod responsive;
pub mod review;
pub mod sanitize;
mod shown_text;
mod statusline;
mod tabline;

pub use beside::{Beside, beside_area, split_beside};
pub use block::{Block, KeyHint, draw_block, put_keys, put_keys_on, tint_bar};
pub use block_row::{BlockRow, card_block_row, select_block_row};
pub use context_menu::{MenuArea, context_menu_area, context_menu_item_at, draw_context_menu};
pub use dialog::{dialog_hit_test, dialog_window, render_dialog};
pub use file_text::{FileText, draw_file_text, draw_no_file_text, fill_file_text};
pub use frontend::{
    Frontend, InputEvent, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent,
    MouseKind, UiError,
};
pub use git_mark::{file_state_fg, file_state_letter};
pub use grid::{
    Cell, CellGrapheme, CellGrid, CellModifiers, CellStyle, Color, CursorShape, GraphemeInterner,
    InternedGraphemeId,
};
pub use icons::file_icon;
pub use inline_text::InlineText;
pub use overlays::{Span, put_spans, render_compact_fallback};
pub(crate) use pending_badge::draw_pending_badge;
pub use pending_badge::pending_badge_width;
pub use render::message::message_layout;
pub use render::{
    BoxColors, ChatColors, CursorFloatLayout, DiagnosticBlocks, FileIconKind, FileIconPalette,
    PluginColors, PluginRole, SyntaxPalette, SyntaxStyle, TablineTheme, UiTheme,
    cursor_float_layout, debug_line_width, diagnostic_fg, diagnostic_sign, draw_debug_line,
    fold_marker_offset, gutter_parts, gutter_width, render_snapshot_to_grid,
    render_snapshot_with_panel, viewport_text_size,
};
pub use sanitize::{is_unsafe_control, sanitize_char, sanitize_grapheme, sanitize_text};
pub use tabline::{tabline_hit_test, tabline_tab_close_hit};
