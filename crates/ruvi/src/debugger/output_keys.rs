//! Focus targets and keyboard navigation for the debugger output pane.

use ruvi_core::debug_view::OUTPUT_MAX_ROWS;
use ruvi_core::editor::EditorState;
use ruvi_modal::{KeyCode, KeyModifiers, KeyPress};

use super::screen::{DebugScreen, NO_PANEL};
use crate::plugin::{HostRequest, PluginContext};

/// Columns shifted per horizontal scroll key (`h`/`l`, `Left`/`Right`) in
/// unwrapped output mode.
const HSCROLL_STEP: usize = 4;

/// Which part of the debugger currently owns keyboard focus.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Focus {
    #[default]
    None,
    Panel,
    Output,
}

/// Active output text height (excluding the header row), falling back to
/// `OUTPUT_MAX_ROWS - 1` before the first layout pass.
pub(super) fn output_text_rows(editor: &EditorState) -> usize {
    let fallback = usize::from(OUTPUT_MAX_ROWS.saturating_sub(1)).max(1);
    editor.shown_debug_areas().output.map_or(fallback, |area| {
        usize::from(area.height.saturating_sub(1)).max(1)
    })
}

fn output_text_width(editor: &EditorState) -> usize {
    editor
        .shown_debug_areas()
        .output
        .map_or(1, |area| usize::from(area.width.saturating_sub(1)).max(1))
}

impl DebugScreen {
    pub(super) fn focus_output(&mut self) {
        if self.run.shown.is_none() {
            self.run.message = Some(NO_PANEL.to_owned());
            return;
        }
        self.run.shown = Some(true);
        self.focus = Focus::Output;
    }

    pub(super) fn output_key(&mut self, key: KeyPress, cx: &mut PluginContext<'_>) {
        let control = key.modifiers == KeyModifiers::CTRL;
        let rows = output_text_rows(cx.editor);
        let half = isize::try_from((rows / 2).max(1)).unwrap_or(1);
        let page = isize::try_from(rows.max(1)).unwrap_or(1);
        match key.code {
            KeyCode::Char('d') if control => self.run.output.scroll_by(-half, rows),
            KeyCode::Char('u') if control => self.run.output.scroll_by(half, rows),
            KeyCode::Char('c') if control => self.focus = Focus::None,
            KeyCode::Char('j') | KeyCode::Down => self.run.output.scroll_by(-1, rows),
            KeyCode::Char('k') | KeyCode::Up => self.run.output.scroll_by(1, rows),
            KeyCode::PageDown => self.run.output.scroll_by(-page, rows),
            KeyCode::PageUp => self.run.output.scroll_by(page, rows),
            KeyCode::Char('g') | KeyCode::Home => self.run.output.scroll_to_top(rows),
            KeyCode::Char('G') | KeyCode::End => self.run.output.scroll_to_bottom(),
            KeyCode::Char('w') => {
                self.output_wrap = !self.output_wrap;
                if self.output_wrap {
                    self.output_hscroll = 0;
                }
            }
            KeyCode::Char('h') | KeyCode::Left if !self.output_wrap => {
                self.output_hscroll = self.output_hscroll.saturating_sub(HSCROLL_STEP);
            }
            KeyCode::Char('l') | KeyCode::Right if !self.output_wrap => {
                let max = self.max_output_hscroll(cx.editor, rows);
                self.output_hscroll = self.output_hscroll.saturating_add(HSCROLL_STEP).min(max);
            }
            KeyCode::Char('0') if !self.output_wrap => self.output_hscroll = 0,
            KeyCode::Char('$') if !self.output_wrap => {
                self.output_hscroll = self.max_output_hscroll(cx.editor, rows);
            }
            KeyCode::Tab => {
                if cx.editor.shown_debug_areas().panel.is_some() {
                    self.focus_panel();
                }
            }
            KeyCode::Esc | KeyCode::Char('q') => self.focus = Focus::None,
            KeyCode::Char(':') => cx.request(HostRequest::CommandLine(String::new())),
            _ => Self::debug_key(key, cx),
        }
    }

    fn max_output_hscroll(&self, editor: &EditorState, rows: usize) -> usize {
        let max_line = self.run.output.max_shown_width(rows);
        let width = output_text_width(editor);
        max_line.saturating_sub(width)
    }
}
