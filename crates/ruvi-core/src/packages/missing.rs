//! Which language a file needs and doesn't have.

use std::path::Path;

use super::Catalog;
use crate::treesitter::{GrammarRegistry, language_of};

impl Catalog {
    /// The language of the file at `path`, when this catalog has it and
    /// `installed` neither has it nor was told to keep it off.
    #[must_use]
    pub fn missing_for(&self, path: &Path, installed: &GrammarRegistry) -> Option<&str> {
        if installed.detect(path).is_some() {
            return None;
        }
        let specs = self.grammars.values();
        language_of(
            path,
            specs.map(|s| (s.name.as_str(), &s.file_names[..], &s.file_types[..])),
        )
        .filter(|name| !installed.knows(name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MARKDOWN: &str = "name = \"markdown\"\nfile_types = [\"md\"]\n";

    fn missing(file: &str, installed: &GrammarRegistry) -> Option<String> {
        let catalog = Catalog::builtin();
        let name = catalog.missing_for(Path::new(file), installed);
        name.map(str::to_owned)
    }

    #[test]
    fn a_language_of_the_catalog_is_missing_until_it_is_installed() {
        let none = GrammarRegistry::new(None);
        assert_eq!(missing("a/README.MD", &none).as_deref(), Some("markdown"));
        assert_eq!(missing("PKGBUILD", &none).as_deref(), Some("bash"));

        let dir = tempfile::tempdir().unwrap();
        let package = dir.path().join("markdown");
        std::fs::create_dir(&package).unwrap();
        std::fs::write(package.join("grammar.toml"), MARKDOWN).unwrap();
        let installed = GrammarRegistry::new(Some(dir.path().to_path_buf()));
        assert_eq!(missing("README.md", &installed), None);
    }

    #[test]
    fn nothing_is_missing_for_an_unknown_language_or_one_turned_off() {
        let off = GrammarRegistry::new(None).with_disabled(["markdown"]);
        for file in ["README.md", "notes.txt", "LICENSE"] {
            assert_eq!(missing(file, &off), None, "{file}");
        }
    }
}
