//! What each key does on the `:packages` screen.

use ruvi_modal::{KeyCode, KeyPress};

use super::{Packages, lock};

impl Packages {
    fn handle_confirm_key(&mut self, key: KeyPress) {
        let ctrl = key.modifiers.ctrl;
        match key.code {
            KeyCode::Char('y' | 'Y') if !ctrl && !key.modifiers.alt => {
                if let Some(confirm) = self.confirm.take() {
                    self.start(confirm.job);
                }
            }
            KeyCode::Char('n' | 'N') if !ctrl && !key.modifiers.alt => {
                self.confirm = None;
            }
            KeyCode::Enter | KeyCode::Esc => {
                self.confirm = None;
            }
            KeyCode::Char('c') if ctrl => {
                self.confirm = None;
            }
            _ => {}
        }
    }

    fn handle_filter_key(&mut self, key: KeyPress) {
        let ctrl = key.modifiers.ctrl;
        match key.code {
            KeyCode::Esc => {
                self.filtering = false;
                self.filter.clear();
                self.clamp_selection();
            }
            KeyCode::Char('c') if ctrl => {
                self.filtering = false;
                self.filter.clear();
                self.clamp_selection();
            }
            KeyCode::Enter => {
                self.filtering = false;
            }
            KeyCode::Backspace => {
                self.filter.pop();
                self.clamp_selection();
            }
            KeyCode::Down => self.move_selection(1),
            KeyCode::Up => self.move_selection(-1),
            KeyCode::Char('n' | 'j') if ctrl => self.move_selection(1),
            KeyCode::Char('p' | 'k') if ctrl => self.move_selection(-1),
            KeyCode::Char(c) if !ctrl && !key.modifiers.alt => {
                self.filter.push(c);
                self.clamp_selection();
            }
            _ => {}
        }
    }

    /// Whether `key` is the `:` of the editor, not a character for the filter.
    pub(super) fn opens_command_line(&self, key: KeyPress) -> bool {
        key == KeyPress::char(':') && self.confirm.is_none() && !self.filtering
    }

    pub(super) fn handle_key_inner(&mut self, key: KeyPress) {
        if self.confirm.is_some() {
            self.handle_confirm_key(key);
            return;
        }
        if self.filtering {
            self.handle_filter_key(key);
            return;
        }
        let ctrl = key.modifiers.ctrl;
        match key.code {
            KeyCode::Esc => {
                if !self.filter.is_empty() {
                    self.filter.clear();
                    self.clamp_selection();
                } else if lock(&self.shared).notice.is_some() {
                    self.clear_notice();
                } else {
                    self.close();
                }
            }
            KeyCode::Char('c' | 'q') if ctrl => self.close(),
            KeyCode::Down => self.move_selection(1),
            KeyCode::Up => self.move_selection(-1),
            KeyCode::Char('n' | 'j') if ctrl => self.move_selection(1),
            KeyCode::Char('p' | 'k') if ctrl => self.move_selection(-1),
            KeyCode::Char(_) if ctrl || key.modifiers.alt => {}
            KeyCode::Char('q') => self.close(),
            KeyCode::Char('j') => self.move_selection(1),
            KeyCode::Char('k') => self.move_selection(-1),
            KeyCode::Char('g') => self.selected = 0,
            KeyCode::Char('G') => self.selected = self.visible_len().saturating_sub(1),
            KeyCode::Tab => self.details = !self.details,
            KeyCode::Char('/') => {
                self.clear_notice();
                self.filtering = true;
            }
            KeyCode::Char('i') => {
                self.clear_notice();
                self.install_selected();
            }
            KeyCode::Char('u') => {
                self.clear_notice();
                self.update_selected();
            }
            KeyCode::Char('U') => {
                self.clear_notice();
                self.update_all();
            }
            KeyCode::Char('X') => {
                self.remove_selected();
            }
            KeyCode::Char('r') => {
                self.clear_notice();
                self.rollback_selected();
            }
            _ => {}
        }
    }
}
