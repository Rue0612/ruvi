//! Tree-sitter integration: bundled static grammars, vendored queries,
//! incremental parsing with a time budget, and viewport-only highlighting.
//!
//! Enabled by the `treesitter` cargo feature; each grammar has its own
//! `ts-<lang>` feature and `grammars` turns them all on.

mod language;
mod syntax;

pub use language::{LanguageConfig, LanguageId};
pub use syntax::{HighlightSpan, Syntax, SyntaxError};

#[cfg(all(test, feature = "grammars"))]
mod tests;
