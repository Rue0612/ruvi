//! Limits on reading a saved file, which may be damaged.
//!
//! The payload of a saved file is text (paths, typed lines, replaced text) and
//! structure (lengths, numbers, flags). Each has its limit.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use postcard::de_flavors::{Flavor, Slice};
use serde::de::DeserializeOwned;

use super::PersistenceError;

/// Room for the header of any saved file.
const MAX_HEADER_BYTES: usize = 64;

/// How large the payload of one kind of saved file may be.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Limits {
    /// Most bytes of the whole payload, uncompressed.
    pub payload: usize,
    /// Most bytes of the payload that are not text.
    pub structure: usize,
}

/// Reads the saved file at `path`, unless it is larger than Ruvi writes one.
pub(crate) fn read_saved(path: &Path, limits: Limits) -> Result<Vec<u8>, PersistenceError> {
    let limit = MAX_HEADER_BYTES + lz4_flex::block::get_maximum_output_size(limits.payload);
    let mut bytes = Vec::new();
    File::open(path)?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(PersistenceError::PayloadTooLarge {
            size: bytes.len(),
            limit,
        });
    }
    Ok(bytes)
}

/// Deserializes `raw`, which may hold at most `max_structure` bytes besides text.
pub(super) fn from_bytes<T: DeserializeOwned>(
    raw: &[u8],
    max_structure: usize,
) -> postcard::Result<T> {
    let mut deserializer = postcard::Deserializer::from_flavor(Limited {
        bytes: Slice::new(raw),
        structure_left: max_structure,
    });
    T::deserialize(&mut deserializer)
}

/// A slice that ends early once too much of it was structure.
struct Limited<'de> {
    bytes: Slice<'de>,
    structure_left: usize,
}

impl<'de> Flavor<'de> for Limited<'de> {
    type Remainder = &'de [u8];
    type Source = &'de [u8];

    /// Lengths, numbers and flags are read one byte at a time.
    fn pop(&mut self) -> postcard::Result<u8> {
        self.structure_left = self
            .structure_left
            .checked_sub(1)
            .ok_or(postcard::Error::DeserializeUnexpectedEnd)?;
        self.bytes.pop()
    }

    fn size_hint(&self) -> Option<usize> {
        self.bytes.size_hint()
    }

    /// Text is read whole.
    fn try_take_n(&mut self, count: usize) -> postcard::Result<&'de [u8]> {
        self.bytes.try_take_n(count)
    }

    fn finalize(self) -> postcard::Result<&'de [u8]> {
        self.bytes.finalize()
    }
}

#[cfg(test)]
#[path = "limits_tests.rs"]
mod tests;
