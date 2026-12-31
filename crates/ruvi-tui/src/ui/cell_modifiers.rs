//! Text styling of a grid cell.

use std::ops::{BitOr, BitOrAssign};

/// Bitmask of cell text styling attributes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct CellModifiers(u16);

impl CellModifiers {
    /// No text styling modifiers.
    pub const NONE: Self = Self(0);
    /// Bold / bright intensity (`SGR 1`).
    pub const BOLD: Self = Self(1 << 0);
    /// Italic text (`SGR 3`).
    pub const ITALIC: Self = Self(1 << 1);
    /// Straight underline (`SGR 4`).
    pub const UNDERLINE: Self = Self(1 << 2);
    /// Curly diagnostic underline (`SGR 4:3`).
    pub const UNDERCURL: Self = Self(1 << 3);
    /// Reverse video (`SGR 7`).
    pub const REVERSE: Self = Self(1 << 4);
    /// Dim / faint intensity (`SGR 2`).
    pub const DIM: Self = Self(1 << 5);
    /// A state that only colors show, such as a selection or active tab.
    /// Drawn as reverse video when colors are off, and ignored otherwise.
    pub const MARKED: Self = Self(1 << 6);
    /// A secondary state that only colors show, such as a non-current search
    /// match. Drawn as underline when colors are off, and ignored otherwise.
    pub const MARKED_SUBTLE: Self = Self(1 << 7);
    /// Crossed-out text (`SGR 9`).
    pub const CROSSED: Self = Self(1 << 8);

    /// Returns `true` if no modifiers are enabled.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Returns `true` if all modifiers in `other` are set in `self`.
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    /// Returns the union of `self` and `other`.
    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Enables all modifiers in `other`.
    pub fn insert(&mut self, other: Self) {
        self.0 |= other.0;
    }

    /// Clears all modifiers in `other`.
    pub fn remove(&mut self, other: Self) {
        self.0 &= !other.0;
    }
}

impl BitOr for CellModifiers {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self::Output {
        self.union(rhs)
    }
}

impl BitOrAssign for CellModifiers {
    fn bitor_assign(&mut self, rhs: Self) {
        self.insert(rhs);
    }
}
