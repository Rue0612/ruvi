//! Tree-sitter integration: bundled static grammars, vendored queries,
//! incremental parsing with a time budget, and viewport-only highlighting.
//!
//! Enabled by the `treesitter` cargo feature. No grammar is compiled into
//! the binary: every language is an installable grammar package, see
//! [`GrammarRegistry`].

mod captures;
mod colors;
mod highlights;
mod indent;
mod injections;
mod language;
mod library;
mod manifest;
mod once;
mod queries;
mod syntax;

pub(crate) use colors::{Colors, Source};
pub use language::{
    GrammarError, GrammarRegistry, LanguageConfig, install_package, remove_package,
};
pub(crate) use language::{copy_dir, language_of};
pub use library::drop_source;
pub use manifest::{GrammarDownload, GrammarManifest, PACKAGE_FORMAT, read_manifest};
pub use once::{ColorSpan, colors_of_text};
pub use syntax::{FoldRange, HighlightSpan, Syntax, SyntaxError};

#[cfg(test)]
mod highlights_tests;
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
