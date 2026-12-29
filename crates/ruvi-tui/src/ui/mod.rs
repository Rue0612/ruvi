//! Terminal-agnostic UI primitives, cell grid, sanitizer, and viewport renderer.

mod beside;
mod block;
mod cell_modifiers;
pub mod chat;
pub mod chat_card;
mod context_menu;
mod dialog;
pub mod docked_input;
mod file_text;
pub mod flow;
pub mod frontend;
pub mod grid;
pub mod icons;
mod overlays;
mod pending_badge;
pub mod render;
pub mod responsive;
pub mod review;
pub mod sanitize;
pub mod selection;
mod shown_text;
mod statusline;
mod tabline;

pub use beside::{Beside, beside_area, split_beside};
pub use block::{Block, KeyHint, draw_block, put_keys, select_block_row};
pub use context_menu::{MenuArea, context_menu_area, context_menu_item_at, draw_context_menu};
pub use dialog::{dialog_hit_test, dialog_window, render_dialog};
pub use file_text::{FileText, draw_file_text, draw_no_file_text, file_text_lines, fill_file_text};
pub use frontend::{
    Frontend, InputEvent, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent,
    MouseKind, UiError,
};
pub use grid::{
    Cell, CellGrapheme, CellGrid, CellModifiers, Color, CursorShape, GraphemeInterner,
    InternedGraphemeId,
};
pub use icons::file_icon;
pub use overlays::{Span, put_spans, render_compact_fallback};
pub(crate) use pending_badge::draw_pending_badge;
pub use pending_badge::pending_badge_width;
pub use render::message::message_layout;
pub use render::{
    ChatColors, FileIconKind, FileIconPalette, PluginColors, PluginRole, SyntaxPalette,
    SyntaxStyle, TablineTheme, UiTheme, draw_rounded_box, fold_marker_offset, gutter_parts,
    gutter_width, render_snapshot_to_grid, render_snapshot_with_panel, viewport_text_size,
};
pub use sanitize::{is_unsafe_control, sanitize_char, sanitize_grapheme, sanitize_text};
pub use selection::{
    SELECTION_GLYPH, SELECTION_MARKER, SELECTION_MARKER_WIDTH, SELECTION_PADDING,
    draw_selection_marker,
};
pub use tabline::{tabline_hit_test, tabline_tab_close_hit};
