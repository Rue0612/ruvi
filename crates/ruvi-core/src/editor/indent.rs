//! Indentation by the syntax tree, asked for while the text is being typed.

use super::*;

/// The widths indentation counts in.
#[derive(Clone, Copy, Debug)]
pub struct IndentWidths {
    /// Columns of one indent level.
    pub shiftwidth: usize,
    /// Columns a tab advances to the next multiple of.
    pub tabstop: usize,
}

/// Longest a keypress waits for the parse. A file that needs more keeps the
/// copied indent until the frames' parsing catches up.
#[cfg(feature = "treesitter")]
const PARSE_BUDGET: std::time::Duration = std::time::Duration::from_millis(30);

impl EditorState {
    /// Turns indentation by the syntax tree on or off (on by default).
    pub const fn set_syntax_indent(&mut self, enabled: bool) {
        self.syntax_indent = enabled;
    }

    /// The columns row `row` of the active buffer should be indented by, from
    /// its grammar's `indents.scm`. Parses the pending edits first. `None`
    /// when the grammar has nothing to say about it, and always without the
    /// `treesitter` feature.
    #[must_use]
    #[cfg_attr(
        not(feature = "treesitter"),
        expect(
            clippy::missing_const_for_fn,
            clippy::unused_self,
            unused_variables,
            reason = "stub"
        )
    )]
    pub fn syntax_indent(&mut self, row: usize, widths: IndentWidths) -> Option<usize> {
        #[cfg(feature = "treesitter")]
        {
            if !self.syntax_indent {
                return None;
            }
            let id = self.active_buffer_id();
            self.syntax_map.sync(&mut self.buffers, &[id], PARSE_BUDGET);
            let _ = self.syntax_map.take_drained_edits();
            let rope = self.buffers.get(&id)?.rope();
            self.syntax_map.indent_columns(id, rope, row, widths)
        }
        #[cfg(not(feature = "treesitter"))]
        None
    }
}
