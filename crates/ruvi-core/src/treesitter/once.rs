//! Coloring a text once, off the main thread, for a view that isn't a buffer.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ropey::Rope;

use super::colors::{Colors, Source};
use super::language::{GrammarRegistry, LanguageConfig};
use super::syntax::Syntax;
use crate::highlight::HighlightGroup;

/// A colored part of a text: its first byte, the byte after it, its color.
pub type ColorSpan = (usize, usize, HighlightGroup);

/// The colors of `text`, a file called `path`, in order and apart from each
/// other. Empty without a grammar that is ready to use, and when the text takes
/// longer than `budget` to parse. No parser is ever compiled for it.
#[must_use]
pub fn colors_of_text(
    registry: &GrammarRegistry,
    path: &Path,
    text: &Rope,
    budget: Duration,
) -> Vec<ColorSpan> {
    let syntax = registry
        .detect(path)
        .and_then(|name| registry.load_built(&name))
        .and_then(|config| Syntax::new(config).ok());
    let Some(mut syntax) = syntax else {
        return Vec::new();
    };
    if syntax.parse(text, budget).is_err() {
        return Vec::new();
    }
    let source = Source {
        registry,
        syntax: &syntax,
        rope: text,
    };
    let deadline = Instant::now() + budget;
    let (paint, _) = Colors::default().find(source, 0..text.len_bytes(), deadline);
    paint
        .into_iter()
        .filter_map(|(bytes, color)| Some((bytes.start, bytes.end, color?)))
        .collect()
}

impl GrammarRegistry {
    /// [`Self::load`], but only for a grammar that is loaded already or whose
    /// package holds nothing to compile.
    pub(super) fn load_built(&self, name: &str) -> Option<Arc<LanguageConfig>> {
        let loaded = self
            .loaded
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(name)
            .cloned();
        if let Some(result) = loaded {
            return result.ok();
        }
        let packages = self.packages();
        let package = packages.iter().find(|p| p.manifest.name == name)?;
        if package.dir.join("src").exists() {
            return None;
        }
        self.load(name).ok()
    }
}
