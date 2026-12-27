//! Ruvi's own files, which no plugin may change (decision 0065).

use std::path::{Path, PathBuf};

use super::places::Refused;
use super::way::{Way, follow};

/// Ruvi's own files that no plugin may change: they decide what plugins may
/// do, or run outside the sandbox. Their links are resolved once, here.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OwnFiles {
    files: Vec<OwnFile>,
    /// Real folders that some plugin may change.
    pub(super) changeable: Vec<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct OwnFile {
    /// What the user calls it.
    name: &'static str,
    /// It, its folder, what both lead to and every link on the way. Changing a
    /// folder that holds one of these can replace it.
    found: Vec<PathBuf>,
    /// Its real path, when nothing in it may change either.
    folder: Option<PathBuf>,
}

impl OwnFile {
    fn new(path: &Path, name: &'static str) -> Self {
        // It can be missing now and made later: then this is where.
        let Way { real, links, .. } = follow(path);
        let mut found = vec![path.to_path_buf(), real];
        found.extend(links);
        let parents = found.iter().filter_map(|path| path.parent());
        let parents: Vec<_> = parents.map(Path::to_path_buf).collect();
        found.extend(parents);
        Self {
            name,
            found,
            folder: None,
        }
    }
}

impl OwnFiles {
    /// Protects `path` from plugins that may change a folder that holds it.
    /// `name` is what the user calls it.
    pub fn add_file(&mut self, path: &Path, name: &'static str) {
        self.files.push(OwnFile::new(path, name));
    }

    /// Protects `path` and everything in it, except what
    /// [`Self::add_changeable`] adds.
    pub fn add_folder(&mut self, path: &Path, name: &'static str) {
        self.files.push(OwnFile {
            folder: Some(follow(path).real),
            ..OwnFile::new(path, name)
        });
    }

    /// Plugins may change `folder`. Links in it can be their work, so none may
    /// choose what another path means.
    pub fn add_changeable(&mut self, folder: &Path) {
        self.changeable.push(follow(folder).real);
    }

    /// Checks that a plugin may change `place`, whose real path is `real`.
    ///
    /// # Errors
    /// [`Refused::Own`] when it reaches one of these files.
    pub fn check(&self, place: &Path, real: &Path) -> Result<(), Refused> {
        let reached = self.files.iter().find(|own| {
            let held = |file: &PathBuf| file.starts_with(place) || file.starts_with(real);
            let inside = |folder: &PathBuf| {
                // One that holds the folder itself is no exception in it.
                let within = |dir: &PathBuf| real.starts_with(dir) && !folder.starts_with(dir);
                real.starts_with(folder) && !self.changeable.iter().any(within)
            };
            own.found.iter().any(held) || own.folder.as_ref().is_some_and(inside)
        });
        reached.map_or(Ok(()), |own| {
            Err(Refused::Own {
                place: place.to_path_buf(),
                name: own.name,
            })
        })
    }
}
