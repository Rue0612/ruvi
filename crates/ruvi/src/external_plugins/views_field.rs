//! The text field of a view ([`ViewField`], decision 0098): one line the user
//! writes or pastes, sent to the view's plugin only on `<CR>`.
//!
//! The text may be a secret. It lives here and nowhere else until then: no
//! history, log, register or recovery copy gets it, and neither does another
//! plugin, whose new window goes under the one the user writes in.

use std::time::Instant;

use ruvi_core::text_input::TextInput;
use ruvi_modal::{KeyCode, KeyPress};
use ruvi_protocols::plugin::{FieldMask, Style, UiFieldSubmitParams, View, ViewField};
use ruvi_tui::ui::{CellGrid, CellModifiers, CellStyle, CursorShape, UiTheme};

use super::super::docked_keys::{InputKey, input_key};
use super::super::view_style::style_color;
use super::super::views_draw::fill_row;
use super::{Outgoing, PluginViews};

/// Rows a field takes: its label and its box.
pub(in crate::external_plugins) const FIELD_ROWS: usize = 2;
/// Most characters a field holds.
const MAX_FIELD_CHARS: usize = 16_384;
/// Most characters of a field's label.
const MAX_LABEL_CHARS: usize = 80;
/// Most characters [`FieldMask::AllButStart`] shows.
const START_CHARS: usize = 10;
/// It shows at most one character in this many, so a short text stays hidden.
const START_PART: usize = 3;
/// Blank columns on each side of the text in a field's box.
const PADDING: usize = 1;
/// Columns taken by the field's left bar and the blank after it.
const PREFIX_COLS: usize = 2;
/// Left prefix when the field has the keyboard.
const FOCUSED_PREFIX: &str = "\u{258e} ";
/// Left prefix when the field does not have the keyboard.
const UNFOCUSED_PREFIX: &str = "  ";
/// The keys of a field, as the view's legend names them.
const SEND: (&str, &str) = ("Enter", "send");
const MOVE: (&str, &str) = ("Tab", "move");
const CANCEL: (&str, &str) = ("Esc", "cancel");

/// What the user wrote in a view's field.
#[derive(Default)]
pub(in crate::external_plugins) struct Field {
    input: TextInput,
    /// The keys go to the lines below instead.
    left: bool,
    /// The user manually scrolled away while the field still has the keyboard.
    scrolled_away: bool,
    /// Since when it is in front of the user, until it takes a key.
    pub(super) seen: Option<Instant>,
    /// It took a key that was meant for it.
    pub(super) used: bool,
}

/// How many lines of `view` are above its field. `None` without a field.
pub(in crate::external_plugins) fn lines_above(view: &View) -> Option<usize> {
    let field = view.field.as_ref()?;
    Some(field.at.unwrap_or(view.lines.len()))
}

/// Whether line `idx` of `view` is one to choose from.
pub(in crate::external_plugins) fn is_choice(view: &View, idx: usize) -> bool {
    view.list && lines_above(view).is_none_or(|above| idx >= above)
}

/// The first line of `view` that the cursor may be on; `None` when a view
/// with a field has nothing to choose from.
pub(super) fn first_choice(view: &View) -> Option<usize> {
    let Some(above) = lines_above(view) else {
        return Some(0);
    };
    let has_text = |line: &Vec<_>| {
        line.iter()
            .any(|span: &ruvi_protocols::plugin::Span| !span.text.trim().is_empty())
    };
    let choice = |&(idx, line): &(usize, &Vec<_>)| has_text(line) && view.can_select(idx);
    let (first, _) = view.lines.iter().enumerate().skip(above).find(choice)?;
    view.list.then_some(first)
}

/// Checks the field of `view`.
pub(super) fn check(view: &View) -> Result<(), String> {
    let Some(field) = &view.field else {
        return Ok(());
    };
    if field.label.chars().count() > MAX_LABEL_CHARS {
        return Err(format!(
            "a field's label may have at most {MAX_LABEL_CHARS} characters"
        ));
    }
    if field.at.is_some_and(|at| at > view.lines.len()) {
        return Err("`at` counts more lines than the view has".to_owned());
    }
    Ok(())
}

/// Whether `key` moves between a field and the lines below it.
pub(super) fn is_move_key(key: KeyPress) -> bool {
    matches!(key.normalized().code, KeyCode::Tab | KeyCode::BackTab)
}

/// The keys the legend of `view` shows while its field has the keyboard.
pub(in crate::external_plugins) fn field_legend(view: &View) -> Vec<(&'static str, &'static str)> {
    let moves = first_choice(view).map(|_| MOVE);
    [Some(SEND), moves, Some(CANCEL)]
        .into_iter()
        .flatten()
        .collect()
}

/// The field's key that the legend shows while a line below it has the
/// keyboard.
pub(in crate::external_plugins) fn choice_legend(
    view: &View,
) -> Option<(&'static str, &'static str)> {
    view.field.as_ref().map(|_| MOVE)
}

/// The state of the field of `next`, which takes the place of `old` with
/// `state`. The text stays only in a field that asks for the same and hides
/// it the same way, so an update can't show it or give it another meaning.
pub(super) fn updated(state: Option<Field>, old: &View, next: &View) -> Option<Field> {
    let asks = |field: &ViewField| (field.label.clone(), field.mask);
    let new = next.field.as_ref()?;
    let same = old.field.as_ref().map(asks) == Some(asks(new));
    let mut state = state.filter(|_| same).unwrap_or_default();
    let had_left = state.left;
    state.left &= first_choice(next).is_some();
    if had_left && !state.left {
        state.scrolled_away = false;
    }
    Some(state)
}

impl Field {
    /// Whether the field has the keyboard.
    pub(in crate::external_plugins) const fn has_keys(&self) -> bool {
        !self.left
    }

    /// Whether the user manually scrolled away from the field.
    pub(in crate::external_plugins) const fn is_scrolled_away(&self) -> bool {
        self.scrolled_away
    }

    /// Sets whether the user manually scrolled away from the field.
    pub(in crate::external_plugins) const fn set_scrolled_away(&mut self, away: bool) {
        self.scrolled_away = away;
    }

    /// Gives the keyboard to the field, or to the lines below it.
    pub(super) const fn focus(&mut self, on: bool) {
        self.left = !on;
        if on {
            self.scrolled_away = false;
        }
    }

    /// Whether the user is in the middle of writing in it.
    pub(super) fn is_writing(&self) -> bool {
        self.has_keys() && !self.input.text().is_empty()
    }

    /// The part of the text that fits in `cols` columns with the cursor, as
    /// the screen shows it, and the cursor's column.
    fn shown(&self, mask: Option<FieldMask>, cols: usize) -> (String, usize) {
        self.input.one_line(cols, |all| match mask {
            None => all,
            Some(FieldMask::All) => 0,
            Some(FieldMask::AllButStart) => START_CHARS.min(all / START_PART),
        })
    }

    /// Draws the field's row `row` of [`FIELD_ROWS`] at `(screen_row, col)`,
    /// `cols` columns wide, and puts the cursor in it when it has the
    /// keyboard.
    pub(in crate::external_plugins) fn draw_row(
        &self,
        field: &ViewField,
        row: usize,
        (screen_row, col): (u16, u16),
        cols: usize,
        grid: &mut CellGrid,
        theme: &UiTheme,
    ) {
        if row == 0 {
            let bg = theme.block_bg();
            fill_row(grid, screen_row, col, cols, bg, theme);
            let _ = grid.write_text(
                screen_row,
                col,
                cols,
                &field.label,
                CellStyle::new(style_color(Style::Muted, theme), bg, CellModifiers::NONE),
            );
            return;
        }
        // A darker panel than the window around it. The bar of the field that
        // has the keys and the underlined span survive `NO_COLOR`.
        let bg = theme.float_bg;
        fill_row(grid, screen_row, col, cols, bg, theme);
        let input_end = cols.saturating_sub(PADDING);
        let prefix = if self.has_keys() {
            FOCUSED_PREFIX
        } else {
            UNFOCUSED_PREFIX
        };
        let prefix_col = col.saturating_add(u16::try_from(PADDING).unwrap_or(u16::MAX));
        let _ = grid.write_text(
            screen_row,
            prefix_col,
            input_end.saturating_sub(PADDING),
            prefix,
            CellStyle::new(theme.float_border_fg, bg, CellModifiers::NONE),
        );
        let input_start = PADDING + PREFIX_COLS;
        let room = input_end.saturating_sub(input_start);
        let fg = style_color(Style::Normal, theme);
        if screen_row < grid.height() {
            let width = grid.width();
            for off in input_start..input_end {
                let cell_col = col.saturating_add(u16::try_from(off).unwrap_or(u16::MAX));
                if cell_col >= width {
                    break;
                }
                grid.set_cell_with_char(
                    screen_row,
                    cell_col,
                    ' ',
                    fg,
                    bg,
                    None,
                    CellModifiers::UNDERLINE,
                );
            }
        }
        let (text, cursor) = self.shown(field.mask, room);
        if self.has_keys() && input_start < cols {
            let cursor = u16::try_from(input_start + cursor).unwrap_or(u16::MAX);
            let at = (screen_row, col.saturating_add(cursor));
            grid.set_cursor(Some(at), CursorShape::Bar);
        }
        let text_col = col.saturating_add(u16::try_from(input_start).unwrap_or(u16::MAX));
        let _ = grid.write_text(
            screen_row,
            text_col,
            input_end.saturating_sub(input_start),
            &text,
            CellStyle::new(fg, bg, CellModifiers::UNDERLINE),
        );
    }
}

impl PluginViews {
    /// Whether the user is writing in the field of the topmost view.
    #[must_use]
    pub fn is_writing(&self) -> bool {
        let field = self.views.last().and_then(|v| v.field.as_ref());
        field.is_some_and(Field::is_writing)
    }

    /// Where a new view of `owner` goes: on top, but under the view of
    /// another plugin whose field has the keyboard, so that no plugin gets
    /// what the user writes for another.
    pub(super) fn place_for(&self, owner: &str) -> usize {
        let top = self.views.last().filter(|v| v.owner != owner);
        let writing = top
            .and_then(|v| v.field.as_ref())
            .is_some_and(Field::has_keys);
        self.views.len() - usize::from(writing)
    }

    /// Feeds `key` to the field of the topmost view, or moves to or from it.
    /// Returns whether it took the key.
    pub(super) fn field_key(&mut self, key: KeyPress) -> bool {
        let Some(top) = self.views.last_mut() else {
            return false;
        };
        let Some(field) = top.field.as_mut() else {
            return false;
        };
        let first = first_choice(&top.view);
        if field.left {
            let up = matches!(key.code, KeyCode::Up)
                || (key.modifiers.is_empty() && key.code == KeyCode::Char('k'));
            let back = is_move_key(key) || (up && Some(top.cursor) == first);
            if back {
                field.focus(true);
            }
            return back;
        }
        if is_move_key(key) {
            if first.is_some() {
                field.focus(false);
            } else {
                field.scrolled_away = false;
            }
            return true;
        }
        if key.code == KeyCode::Down {
            if first.is_some() {
                field.focus(false);
                return true;
            }
            return false;
        }
        if matches!(key.code, KeyCode::PageUp | KeyCode::PageDown | KeyCode::Up) {
            return false;
        }
        match input_key(key) {
            InputKey::Leave => self.close_top(Instant::now()),
            InputKey::Submit => {
                field.scrolled_away = false;
                if !field.input.text().trim().is_empty() {
                    self.outbox.push(Outgoing::Field {
                        plugin: top.owner.clone(),
                        params: UiFieldSubmitParams {
                            view: top.id,
                            text: field.input.take(),
                        },
                    });
                }
            }
            InputKey::Insert(ch) if ch != '\n' => {
                field.scrolled_away = false;
                field
                    .input
                    .insert_line(ch.encode_utf8(&mut [0; 4]), MAX_FIELD_CHARS);
            }
            InputKey::Move(edit) | InputKey::Edit(edit) => {
                field.scrolled_away = false;
                edit(&mut field.input);
            }
            // One line and no history, so the keys for them do nothing.
            InputKey::Insert(_) | InputKey::Ignore => {}
        }
        true
    }

    /// Puts pasted `text` in the field of the topmost view, and the keyboard
    /// with it. Returns whether it has one on the screen.
    pub(super) fn field_paste(&mut self, text: &str) -> bool {
        let shown = self.is_drawn(self.screen);
        let Some(field) = self.views.last_mut().and_then(|v| v.field.as_mut()) else {
            return false;
        };
        if shown {
            field.focus(true);
            field.input.insert_line(text, MAX_FIELD_CHARS);
        }
        shown
    }

    /// Whether the topmost view fits on a screen of size `term`.
    pub(super) fn is_drawn(&self, term: Option<(u16, u16)>) -> bool {
        let top = self.views.last().zip(term);
        top.is_some_and(|(v, (cols, rows))| self.rect_of(&v.view, cols, rows).is_some())
    }
}

#[cfg(test)]
#[path = "views_field_tests.rs"]
mod tests;
