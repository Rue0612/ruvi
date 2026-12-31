//! Files outside a project that its own server led the user to, such as the
//! code of a library that `gd` opens (decision 0136).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use super::LspClient;
use super::manager::ServerKey;
use super::navigate::NavLocation;

/// Which server named each file, since Ruvi started.
#[derive(Clone, Debug, Default)]
pub(super) struct LibraryFiles(Arc<Mutex<HashMap<PathBuf, ServerKey>>>);

impl LibraryFiles {
    /// Keeps the files of an answer of `client` that are outside its root.
    pub(super) fn keep(&self, client: &LspClient, found: &[NavLocation]) {
        let mut files = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        for location in found {
            if !location.path.starts_with(client.root()) {
                let key = ServerKey {
                    name: client.name().to_owned(),
                    root: client.root().to_path_buf(),
                };
                files.insert(location.path.clone(), key);
            }
        }
    }

    /// The server `name` that named `file`, if one did.
    pub(super) fn named_by(&self, file: &Path, name: &str) -> Option<ServerKey> {
        let files = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        files.get(file).filter(|key| key.name == name).cloned()
    }
}
