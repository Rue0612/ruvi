//! Bundled Tree-sitter languages, their vendored queries, and file-type detection.

use std::path::Path;
use std::sync::{Arc, OnceLock};

use tree_sitter::{Language, Query, QueryError};

/// Identifier for every grammar Ruvi knows about.
///
/// A variant always exists, but its grammar is only linked when the matching
/// `ts-<lang>` cargo feature is enabled; see [`LanguageId::is_available`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum LanguageId {
    /// Bash / POSIX shell scripts.
    Bash,
    /// C sources and headers.
    C,
    /// C++ sources and headers.
    Cpp,
    /// Unified diffs and patches.
    Diff,
    /// HTML documents.
    Html,
    /// JSON documents.
    Json,
    /// Lua scripts.
    Lua,
    /// Markdown block structure.
    Markdown,
    /// Markdown inline content (emphasis, links, code spans).
    MarkdownInline,
    /// Rust sources.
    Rust,
    /// TOML documents.
    Toml,
}

impl LanguageId {
    /// Every known language, in a stable order.
    pub const ALL: [Self; 11] = [
        Self::Bash,
        Self::C,
        Self::Cpp,
        Self::Diff,
        Self::Html,
        Self::Json,
        Self::Lua,
        Self::Markdown,
        Self::MarkdownInline,
        Self::Rust,
        Self::Toml,
    ];

    /// Canonical lowercase name (matches the `queries/<name>/` directory and Neovim's filetype).
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Bash => "bash",
            Self::C => "c",
            Self::Cpp => "cpp",
            Self::Diff => "diff",
            Self::Html => "html",
            Self::Json => "json",
            Self::Lua => "lua",
            Self::Markdown => "markdown",
            Self::MarkdownInline => "markdown_inline",
            Self::Rust => "rust",
            Self::Toml => "toml",
        }
    }

    /// Looks a language up by its canonical name or a common alias (`sh`, `md`, `c++`, ...).
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        let lang = match name.to_ascii_lowercase().as_str() {
            "bash" | "sh" | "zsh" | "shell" => Self::Bash,
            "c" => Self::C,
            "cpp" | "c++" | "cxx" => Self::Cpp,
            "diff" | "patch" => Self::Diff,
            "html" => Self::Html,
            "json" => Self::Json,
            "lua" => Self::Lua,
            "markdown" | "md" => Self::Markdown,
            "markdown_inline" => Self::MarkdownInline,
            "rust" | "rs" => Self::Rust,
            "toml" => Self::Toml,
            _ => return None,
        };
        Some(lang)
    }

    /// Detects the language of a file from its name or extension.
    #[must_use]
    pub fn from_path(path: &Path) -> Option<Self> {
        let file_name = path.file_name()?.to_str()?;
        let by_name = match file_name {
            ".bashrc" | ".bash_profile" | ".bash_logout" | ".profile" | "PKGBUILD" => {
                Some(Self::Bash)
            }
            "Cargo.lock" => Some(Self::Toml),
            _ => None,
        };
        if by_name.is_some() {
            return by_name;
        }
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        let lang = match ext.as_str() {
            "sh" | "bash" => Self::Bash,
            "c" | "h" => Self::C,
            "cc" | "cpp" | "cxx" | "c++" | "hh" | "hpp" | "hxx" | "h++" | "ipp" | "tpp" => {
                Self::Cpp
            }
            "diff" | "patch" => Self::Diff,
            "html" | "htm" | "xhtml" => Self::Html,
            "json" => Self::Json,
            "lua" => Self::Lua,
            "md" | "markdown" | "mkd" => Self::Markdown,
            "rs" => Self::Rust,
            "toml" => Self::Toml,
            _ => return None,
        };
        Some(lang)
    }

    /// Returns `true` when this grammar was compiled into the binary.
    #[must_use]
    pub fn is_available(self) -> bool {
        grammar(self).is_some()
    }

    /// Returns the shared, lazily compiled configuration for this language.
    ///
    /// Returns `Ok(None)` when the grammar's cargo feature is disabled. The
    /// configuration is built once per process and then shared.
    ///
    /// # Errors
    /// Returns the [`QueryError`] if a vendored query fails to compile, which
    /// indicates a bug in the bundled `.scm` files.
    pub fn config(self) -> ConfigResult {
        static CONFIGS: [OnceLock<ConfigResult>; 11] = [const { OnceLock::new() }; 11];
        let idx = Self::ALL
            .iter()
            .position(|&lang| lang == self)
            .unwrap_or_default();
        CONFIGS[idx]
            .get_or_init(|| LanguageConfig::build(self).map(|cfg| cfg.map(Arc::new)))
            .clone()
    }
}

/// Result of building a [`LanguageConfig`] once per process.
type ConfigResult = Result<Option<Arc<LanguageConfig>>, Arc<QueryError>>;

/// A grammar together with its compiled queries.
#[derive(Debug)]
pub struct LanguageConfig {
    id: LanguageId,
    language: Language,
    highlights: Query,
}

impl LanguageConfig {
    fn build(id: LanguageId) -> Result<Option<Self>, Arc<QueryError>> {
        let Some(language) = grammar(id) else {
            return Ok(None);
        };
        let source = highlights_source(id);
        let highlights = Query::new(&language, &source).map_err(Arc::new)?;
        Ok(Some(Self {
            id,
            language,
            highlights,
        }))
    }

    /// The language this configuration belongs to.
    #[must_use]
    pub const fn id(&self) -> LanguageId {
        self.id
    }

    /// The Tree-sitter grammar.
    #[must_use]
    pub const fn language(&self) -> &Language {
        &self.language
    }

    /// The compiled `highlights.scm` query.
    #[must_use]
    pub const fn highlights(&self) -> &Query {
        &self.highlights
    }
}

/// Vendored `highlights.scm` text for a language. C++ inherits C's patterns.
fn highlights_source(id: LanguageId) -> std::borrow::Cow<'static, str> {
    const BASH: &str = include_str!("../../queries/bash/highlights.scm");
    const C: &str = include_str!("../../queries/c/highlights.scm");
    const CPP: &str = include_str!("../../queries/cpp/highlights.scm");
    const DIFF: &str = include_str!("../../queries/diff/highlights.scm");
    const HTML: &str = include_str!("../../queries/html/highlights.scm");
    const JSON: &str = include_str!("../../queries/json/highlights.scm");
    const LUA: &str = include_str!("../../queries/lua/highlights.scm");
    const MARKDOWN: &str = include_str!("../../queries/markdown/highlights.scm");
    const MARKDOWN_INLINE: &str = include_str!("../../queries/markdown_inline/highlights.scm");
    const RUST: &str = include_str!("../../queries/rust/highlights.scm");
    const TOML: &str = include_str!("../../queries/toml/highlights.scm");
    match id {
        LanguageId::Bash => BASH.into(),
        LanguageId::C => C.into(),
        // C++-specific patterns first so they win over the inherited C ones.
        LanguageId::Cpp => format!("{CPP}\n{C}").into(),
        LanguageId::Diff => DIFF.into(),
        LanguageId::Html => HTML.into(),
        LanguageId::Json => JSON.into(),
        LanguageId::Lua => LUA.into(),
        LanguageId::Markdown => MARKDOWN.into(),
        LanguageId::MarkdownInline => MARKDOWN_INLINE.into(),
        LanguageId::Rust => RUST.into(),
        LanguageId::Toml => TOML.into(),
    }
}

/// Returns the statically linked grammar, if its feature is enabled.
#[allow(clippy::match_same_arms)]
fn grammar(id: LanguageId) -> Option<Language> {
    match id {
        #[cfg(feature = "ts-bash")]
        LanguageId::Bash => Some(tree_sitter_bash::LANGUAGE.into()),
        #[cfg(feature = "ts-c")]
        LanguageId::C => Some(tree_sitter_c::LANGUAGE.into()),
        #[cfg(feature = "ts-cpp")]
        LanguageId::Cpp => Some(tree_sitter_cpp::LANGUAGE.into()),
        #[cfg(feature = "ts-diff")]
        LanguageId::Diff => Some(tree_sitter_diff::LANGUAGE.into()),
        #[cfg(feature = "ts-html")]
        LanguageId::Html => Some(tree_sitter_html::LANGUAGE.into()),
        #[cfg(feature = "ts-json")]
        LanguageId::Json => Some(tree_sitter_json::LANGUAGE.into()),
        #[cfg(feature = "ts-lua")]
        LanguageId::Lua => Some(tree_sitter_lua::LANGUAGE.into()),
        #[cfg(feature = "ts-md")]
        LanguageId::Markdown => Some(tree_sitter_md::LANGUAGE.into()),
        #[cfg(feature = "ts-md")]
        LanguageId::MarkdownInline => Some(tree_sitter_md::INLINE_LANGUAGE.into()),
        #[cfg(feature = "ts-rust")]
        LanguageId::Rust => Some(tree_sitter_rust::LANGUAGE.into()),
        #[cfg(feature = "ts-toml")]
        LanguageId::Toml => Some(tree_sitter_toml_ng::LANGUAGE.into()),
        #[allow(unreachable_patterns)]
        _ => None,
    }
}
