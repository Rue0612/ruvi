//! The colors and folds of a text that Ruvi wrote itself, such as
//! `:checkhealth`. A file has them from its grammar.

use std::collections::BTreeMap;

use crate::buffer::Buffer;
use crate::coords::BufferRow;
use crate::highlight::RowHighlights;
use crate::tx::BufferVersion;

/// The colors and folds of a buffer's text. They hold until it is edited.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ViewLook {
    /// The colored spans of each row.
    pub highlights: BTreeMap<BufferRow, RowHighlights>,
    /// Folds as `(first_row, last_row)`.
    pub folds: Vec<(usize, usize)>,
}

/// A [`ViewLook`] and the text it belongs to.
#[derive(Clone, Debug)]
pub(crate) struct LookOfVersion {
    version: BufferVersion,
    look: ViewLook,
}

impl Buffer {
    /// Gives the text its colors and folds, until it is edited.
    pub fn set_look(&mut self, look: ViewLook) {
        let version = self.version();
        self.look = Some(Box::new(LookOfVersion { version, look }));
    }

    /// The colors and folds Ruvi gave this text.
    #[must_use]
    pub fn look(&self) -> Option<&ViewLook> {
        let given = self.look.as_deref()?;
        (given.version == self.version()).then_some(&given.look)
    }
}

#[cfg(test)]
#[path = "view_look_tests.rs"]
mod tests;
