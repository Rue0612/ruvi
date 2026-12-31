//! Query files that a grammar's repository lacks, taken from a shared one.

use std::collections::BTreeMap;
use std::path::Path;

use super::licenses;
use super::{GitSource, PackageError, QuerySource};

/// Lazily fetched [`QuerySource`] checkouts (one per commit), shared by
/// one install batch.
pub(super) struct ExtraQueries<'a> {
    source: Option<&'a QuerySource>,
    packages_dir: &'a Path,
    checkouts: BTreeMap<String, tempfile::TempDir>,
    #[cfg(test)]
    fetches: usize,
}

impl<'a> ExtraQueries<'a> {
    pub(super) const fn new(source: Option<&'a QuerySource>, packages_dir: &'a Path) -> Self {
        Self {
            source,
            packages_dir,
            checkouts: BTreeMap::new(),
            #[cfg(test)]
            fetches: 0,
        }
    }

    #[cfg(test)]
    pub(super) const fn fetch_count(&self) -> usize {
        self.fetches
    }

    /// Copies the source's query files for `grammar` into its
    /// `package`, with their license,
    /// unless the grammar repository already shipped them. `rev` overrides
    /// the source's pinned commit (from a lockfile).
    ///
    /// Returns the commit the files came from, or `None` when nothing was needed.
    pub(super) fn add_missing(
        &mut self,
        grammar: &str,
        package: &Path,
        rev: Option<&str>,
    ) -> Result<Option<String>, PackageError> {
        let Some(source) = self.source else {
            return Ok(None);
        };
        let queries_dir = &package.join("queries");
        let missing: Vec<&String> = source
            .files
            .iter()
            .filter(|f| is_plain_file_name(f) && !queries_dir.join(f).exists())
            .collect();
        if missing.is_empty() {
            return Ok(None);
        }
        let install_err = |message: String| PackageError::Install {
            name: grammar.to_owned(),
            message,
        };
        let git = GitSource {
            rev: rev.unwrap_or(&source.git.rev).to_owned(),
            ..source.git.clone()
        };
        if !self.checkouts.contains_key(&git.rev) {
            let dir = tempfile::Builder::new()
                .prefix(".fetch-queries-")
                .tempdir_in(self.packages_dir)
                .map_err(|e| install_err(e.to_string()))?;
            git.fetch(dir.path())?;
            #[cfg(test)]
            {
                self.fetches += 1;
            }
            self.checkouts.insert(git.rev.clone(), dir);
        }
        let Some(checkout) = self.checkouts.get(&git.rev) else {
            return Ok(None);
        };
        let rel = Path::new(&source.path);
        if rel.is_absolute()
            || rel
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir))
        {
            return Err(install_err(format!(
                "query path `{}` escapes the repository",
                rel.display()
            )));
        }
        let root = checkout.path().join(rel);
        std::fs::create_dir_all(queries_dir).map_err(|e| install_err(e.to_string()))?;
        for file in missing {
            if let Some(text) = resolve_inherited_query(&root, grammar, file, 0) {
                std::fs::write(queries_dir.join(file), text)
                    .map_err(|e| install_err(e.to_string()))?;
            }
        }
        licenses::keep(checkout.path(), &git.url, package)
            .map_err(|e| install_err(e.to_string()))?;
        Ok(Some(git.rev))
    }
}

#[expect(
    clippy::case_sensitive_file_extension_comparisons,
    reason = "query files must end in lowercase `.scm`, exactly"
)]
fn is_plain_file_name(name: &str) -> bool {
    !name.is_empty()
        && name.ends_with(".scm")
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
        && !name.starts_with('.')
}

/// Reads `<root>/<lang>/<file>` and prepends every `; inherits: a,(b)` parent,
/// recursively, so the installed query is self-contained.
fn resolve_inherited_query(root: &Path, lang: &str, file: &str, depth: usize) -> Option<String> {
    let valid = !lang.is_empty() && lang.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    if depth > 8 || !valid {
        return None;
    }
    let own = std::fs::read_to_string(root.join(lang).join(file)).ok()?;
    let mut out = String::new();
    for line in own.lines().take_while(|l| l.starts_with(';')) {
        let Some(list) = line.strip_prefix("; inherits:") else {
            continue;
        };
        for parent in list.split(',') {
            let parent = parent.trim().trim_start_matches('(').trim_end_matches(')');
            if let Some(text) = resolve_inherited_query(root, parent, file, depth + 1) {
                out.push_str(&text);
                out.push('\n');
            }
        }
    }
    out.push_str(&own);
    Some(out)
}
