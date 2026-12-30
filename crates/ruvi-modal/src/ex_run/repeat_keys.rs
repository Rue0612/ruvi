//! `&` and `g&`: the last `:s` again, without the command line.

use super::*;
use crate::ex::LineCommand;

impl ModalEngine {
    /// What `keys` run when they repeat the last `:s` in Normal mode.
    pub(crate) fn repeat_substitute_keys(&mut self, keys: &[KeyPress]) -> Option<Vec<Action>> {
        if self.mode != Mode::Normal {
            return None;
        }
        let command = if keys == [KeyPress::char('&')] {
            LineCommand::repeat_substitute(self.count.unwrap_or(1))
        } else if keys == [KeyPress::char('g'), KeyPress::char('&')] {
            LineCommand::repeat_substitute_everywhere()
        } else {
            return None;
        };
        self.count = None;
        self.grammar.clear();
        Some(vec![Action::RunEx(ExCommand::Lines(Box::new(command)))])
    }
}
