//! Output-pane focus and keyboard scrolling for [`DebugScreen`].

use ruvi_core::editor::EditorState;
use ruvi_modal::{KeyCode, KeyModifiers, KeyPress};

use super::{DebugScreen, Focus, NO_OUTPUT, NO_PANEL};
use crate::plugin::{HostRequest, PluginContext};

impl DebugScreen {
    pub(super) fn focus_output(&mut self, editor: &EditorState) {
        if self.run.shown.is_none() {
            self.run.message = Some(NO_PANEL.to_owned());
            return;
        }
        if self.run.shown == Some(true) && editor.shown_debug_areas().output.is_none() {
            self.run.message = Some(NO_OUTPUT.to_owned());
            return;
        }
        self.run.shown = Some(true);
        self.focus = Focus::Output;
    }

    pub(super) fn switch_to_output(&mut self, cx: &mut PluginContext<'_>) {
        if cx.editor.shown_debug_areas().output.is_some() {
            self.focus = Focus::Output;
        } else {
            cx.request(HostRequest::Message(NO_OUTPUT.to_owned()));
        }
    }

    pub(super) fn output_key(&mut self, key: KeyPress, cx: &mut PluginContext<'_>) {
        let control = key.modifiers == KeyModifiers::CTRL;
        let area = cx.editor.shown_debug_areas().output;
        let page = area.map_or(1_isize, |out| {
            usize::from(out.height.saturating_sub(1).max(1)).cast_signed()
        });
        let half = (page / 2).max(1);
        match key.code {
            KeyCode::Char('d') if control => self.run.output.scroll(-half),
            KeyCode::Char('u') if control => self.run.output.scroll(half),
            KeyCode::Char('c') if control => self.focus = Focus::None,
            KeyCode::Char('j') | KeyCode::Down => self.run.output.scroll(-1),
            KeyCode::Char('k') | KeyCode::Up => self.run.output.scroll(1),
            KeyCode::PageDown => self.run.output.scroll(-page),
            KeyCode::PageUp => self.run.output.scroll(page),
            KeyCode::Char('g') | KeyCode::Home => self.run.output.scroll(isize::MAX),
            KeyCode::Char('G') | KeyCode::End => self.run.output.scroll(isize::MIN),
            KeyCode::Tab | KeyCode::BackTab => {
                if cx.editor.shown_debug_areas().panel.is_some() {
                    self.focus_panel();
                }
            }
            KeyCode::Esc | KeyCode::Char('q') => self.focus = Focus::None,
            KeyCode::Char(':') => cx.request(HostRequest::CommandLine(String::new())),
            _ => Self::debug_key(key, cx),
        }
    }
}
