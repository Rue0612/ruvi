//! What `:LspInfo` shows.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;

use super::manager::{LspManager, ServerKey};

/// Snapshot of language server state for `:LspInfo`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LspStatus {
    /// Configured servers and the languages each handles.
    pub configured: Vec<(String, Vec<String>)>,
    /// Running `(server, root)` instances and attached open-buffer counts.
    pub running: Vec<(ServerKey, usize)>,
    /// Servers that are still starting.
    pub starting: Vec<ServerKey>,
    /// Servers that failed to start, with the last error message.
    pub failed: Vec<(ServerKey, String)>,
    /// Servers blocked because their workspace root is not trusted.
    pub untrusted: Vec<ServerKey>,
    /// Servers blocked because their workspace root is off-limits.
    pub off_limits: Vec<ServerKey>,
}

impl LspStatus {
    /// The sorted state of the servers now.
    pub(super) fn snapshot(
        manager: &LspManager,
        open: &HashMap<PathBuf, Vec<ServerKey>>,
        untrusted: &BTreeSet<ServerKey>,
        off_limits: &BTreeSet<ServerKey>,
    ) -> Self {
        let mut configured: Vec<(String, Vec<String>)> = manager
            .definitions()
            .iter()
            .map(|d| (d.name.clone(), d.languages.clone()))
            .collect();
        configured.sort_by(|a, b| a.0.cmp(&b.0));

        let mut counts: BTreeMap<ServerKey, usize> = BTreeMap::new();
        for (key, _) in manager.clients() {
            counts.entry(key.clone()).or_insert(0);
        }
        for keys in open.values() {
            for key in keys {
                if let Some(n) = counts.get_mut(key) {
                    *n += 1;
                }
            }
        }
        let running = counts.into_iter().collect();

        let mut failed: Vec<(ServerKey, String)> = manager
            .failed()
            .map(|(k, e)| (k.clone(), e.to_owned()))
            .collect();
        failed.sort_by(|a, b| a.0.cmp(&b.0));

        let mut starting: Vec<ServerKey> = manager.starting().cloned().collect();
        starting.sort();

        Self {
            configured,
            running,
            starting,
            failed,
            untrusted: untrusted.iter().cloned().collect(),
            off_limits: off_limits.iter().cloned().collect(),
        }
    }
}
