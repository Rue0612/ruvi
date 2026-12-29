//! What the details panel says about each package. Read with the list, on the
//! worker thread.

use std::collections::HashMap;
use std::path::Path;

use ruvi_core::packages::manager::{Dirs, Kind, Wanted};
use ruvi_core::packages::plugin_manifest::PluginManifestFile;
use ruvi_core::packages::plugins;
use ruvi_core::packages::servers::{ServerSpec, current_platform};
use ruvi_core::packages::status::{Entry, State};
use ruvi_core::packages::{Catalog, servers::ServerCatalog};

use super::rows::{Key, key};

/// Where a package comes from and what it is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Info {
    /// The line a plugin says about itself.
    pub(super) description: Option<String>,
    pub(super) from: Option<String>,
    /// File patterns a grammar colors.
    pub(super) files: Vec<String>,
    /// What `config.toml` lets a plugin do.
    pub(super) permissions: Vec<String>,
}

pub(super) fn collect(
    entries: &[Entry],
    dirs: &Dirs,
    wanted: &Wanted,
    grammars: &Catalog,
    servers: &ServerCatalog,
) -> HashMap<Key, Info> {
    entries
        .iter()
        .map(|e| {
            let info = match e.kind {
                Kind::Grammar => grammar(grammars, &e.name),
                Kind::Server => server(servers, e),
                Kind::Plugin => plugin(&dirs.plugins, wanted, &e.name),
            };
            (key(e), info)
        })
        .collect()
}

fn short_url(url: &str) -> String {
    url.strip_prefix("https://").unwrap_or(url).to_owned()
}

fn grammar(catalog: &Catalog, name: &str) -> Info {
    let Some(spec) = catalog.grammar(name) else {
        return Info::default();
    };
    let files = spec
        .file_types
        .iter()
        .map(|t| format!("*.{t}"))
        .chain(spec.file_names.iter().cloned())
        .collect();
    Info {
        from: Some(short_url(&spec.git.url)),
        files,
        ..Info::default()
    }
}

fn source_of(spec: &ServerSpec) -> String {
    if let Some(download) = spec.download.get(&current_platform()) {
        short_url(&download.url)
    } else if let Some(cargo) = &spec.cargo {
        format!("crates.io: {}", cargo.name)
    } else {
        "your system's package manager".to_owned()
    }
}

fn server(catalog: &ServerCatalog, entry: &Entry) -> Info {
    let from = match &entry.state {
        State::InPath(path) => Some(path.display().to_string()),
        _ => catalog.get(&entry.name).map(source_of),
    };
    Info {
        from,
        ..Info::default()
    }
}

fn plugin(root: &Path, wanted: &Wanted, name: &str) -> Info {
    let spec = wanted.plugins.iter().find(|p| p.name == name);
    let url = spec
        .map(|s| s.url.clone())
        .or_else(|| plugins::read_manifest(root, name).map(|m| m.url));
    let description = PluginManifestFile::load(&plugins::source_dir(root, name), name)
        .ok()
        .and_then(|m| m.plugin.description);
    let permissions = spec
        .map(|s| s.allow.iter().map(ToString::to_string).collect())
        .unwrap_or_default();
    Info {
        description,
        from: url.as_deref().map(short_url),
        files: Vec::new(),
        permissions,
    }
}
