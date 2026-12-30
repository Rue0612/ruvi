//! Tree-sitter integration: bundled static grammars, vendored queries,
//! incremental parsing with a time budget, and viewport-only highlighting.
//!
//! Enabled by the `treesitter` cargo feature. No grammar is compiled into
//! the binary: every language is an installable grammar package, see
//! [`GrammarRegistry`].

mod indent;
mod language;
mod library;
mod once;
mod queries;
mod syntax;

pub use language::{
    GrammarError, GrammarManifest, GrammarRegistry, LanguageConfig, PACKAGE_FORMAT,
    install_package, read_manifest, remove_package,
};
pub use library::drop_source;
pub use once::{ColorSpan, colors_of_text};
pub use syntax::{FoldRange, HighlightSpan, Syntax, SyntaxError};

#[cfg(test)]
mod indent_tests;
#[cfg(test)]
mod library_tests;
#[cfg(test)]
mod once_tests;
#[cfg(test)]
mod overlap_tests;
#[cfg(test)]
mod tests;
