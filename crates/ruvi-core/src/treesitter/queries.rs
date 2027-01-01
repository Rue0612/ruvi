//! The queries a grammar package may add to its highlights: folds and indents.

use std::sync::OnceLock;

use tree_sitter::{Language, Query};

use super::language::LanguageConfig;

impl LanguageConfig {
    /// Adds a `folds.scm` query. A query that does not compile (for example
    /// one written for another grammar version) is logged and ignored, so
    /// highlighting still works without folds.
    #[must_use]
    pub fn with_folds(mut self, folds: &str) -> Self {
        self.folds = optional_query(self.language(), self.name(), "folds.scm", folds);
        self
    }

    /// The compiled `folds.scm` query, if the package has a valid one.
    #[must_use]
    pub const fn folds(&self) -> Option<&Query> {
        self.folds.as_ref()
    }

    /// Adds an `indents.scm` query in nvim-treesitter's captures.
    #[must_use]
    pub fn with_indents(mut self, indents: &str) -> Self {
        self.indents = Indents {
            source: lua_match_as_match(indents),
            query: OnceLock::new(),
        };
        self
    }

    /// The compiled `indents.scm` query, if the package has a valid one. It is
    /// compiled on first use, so opening a file does not pay for it.
    #[must_use]
    pub fn indents(&self) -> Option<&Query> {
        self.indents
            .query
            .get_or_init(|| {
                optional_query(
                    self.language(),
                    self.name(),
                    "indents.scm",
                    &self.indents.source,
                )
            })
            .as_ref()
    }
}

/// `indents.scm` as read, and its query once something asked for it.
#[derive(Debug, Default)]
pub(super) struct Indents {
    source: String,
    query: OnceLock<Option<Query>>,
}

pub(super) fn optional_query(
    language: &Language,
    name: &str,
    file: &str,
    source: &str,
) -> Option<Query> {
    if source.trim().is_empty() {
        return None;
    }
    Query::new(language, source)
        .map_err(|err| log::warn!("ignoring {file} for `{name}`: {err}"))
        .ok()
}

/// Rewrites Neovim's `#lua-match?` as Tree-sitter's `#match?`, which the
/// runtime applies itself. The catalog's patterns use only anchors, sets and
/// `%` before punctuation, which a regular expression writes as `\`.
pub(super) fn lua_match_as_match(source: &str) -> String {
    source
        .split_inclusive('\n')
        .map(|line| {
            if line.contains("#lua-match?") {
                line.replace("#lua-match?", "#match?").replace('%', r"\\")
            } else {
                line.to_owned()
            }
        })
        .collect()
}
