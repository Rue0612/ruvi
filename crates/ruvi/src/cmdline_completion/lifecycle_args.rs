//! Live candidate providers for lifecycle Ex commands (`:LspRestart` and
//! `:PluginRestart`).
//!
//! Both providers read non-blocking snapshots shared with the background LSP
//! sync thread and external plugin supervisor, so Tab completion stays current
//! without blocking the editor thread.

use std::collections::BTreeMap;
use std::sync::{Arc, RwLock};

use ruvi_modal::CompletionResult;
use ruvi_protocols::lsp::sync::LspStatus;
use ruvi_protocols::plugin_host::{PluginState, PluginStatus};

use super::ExCompleter;

/// Non-blocking snapshot provider for language server status.
pub type LspStatusProvider = Arc<dyn Fn() -> LspStatus + Send + Sync>;

/// Non-blocking snapshot provider for declared external plugin status.
pub type PluginStatusProvider = Arc<dyn Fn() -> BTreeMap<String, PluginStatus> + Send + Sync>;

/// Shared read-only candidate providers for `:LspRestart` and `:PluginRestart`.
#[derive(Clone, Default)]
pub struct LifecycleSources {
    lsp: Arc<RwLock<Option<LspStatusProvider>>>,
    plugins: Arc<RwLock<Option<PluginStatusProvider>>>,
}

impl LifecycleSources {
    /// Installs or replaces the live LSP status snapshot provider.
    pub fn set_lsp(&self, provider: Option<LspStatusProvider>) {
        let mut guard = self
            .lsp
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *guard = provider;
    }

    /// Installs or replaces the live external plugin status snapshot provider.
    pub fn set_plugins(&self, provider: Option<PluginStatusProvider>) {
        let mut guard = self
            .plugins
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *guard = provider;
    }

    fn lsp_status(&self) -> Option<LspStatus> {
        let guard = self
            .lsp
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.as_ref().map(|provider| provider())
    }

    fn plugin_status(&self) -> Option<BTreeMap<String, PluginStatus>> {
        let guard = self
            .plugins
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.as_ref().map(|provider| provider())
    }
}

impl ExCompleter {
    /// Creates a completer backed by shared live lifecycle candidate providers.
    #[must_use]
    pub fn with_lifecycle(lifecycle: LifecycleSources) -> Self {
        Self {
            lifecycle,
            ..Self::default()
        }
    }

    /// Completes the optional server name argument for `:LspRestart [server]`.
    pub(super) fn lsp_servers(
        &self,
        arg: &str,
        start: usize,
        max_items: usize,
    ) -> Option<CompletionResult> {
        if arg.contains(char::is_whitespace) {
            return None;
        }
        let status = self.lifecycle.lsp_status()?;
        let entries = lsp_server_entries(&status);
        let items = self.rank(arg, entries.into_iter(), max_items);
        (!items.is_empty()).then_some(CompletionResult { start, items })
    }

    /// Completes the optional plugin name argument for `:PluginRestart [name]`.
    pub(super) fn plugins(
        &self,
        arg: &str,
        start: usize,
        max_items: usize,
    ) -> Option<CompletionResult> {
        if arg.contains(char::is_whitespace) {
            return None;
        }
        let statuses = self.lifecycle.plugin_status()?;
        let entries = statuses.into_iter().map(|(name, st)| {
            let detail = plugin_state_detail(&st);
            (name, String::new(), detail, Vec::new())
        });
        let items = self.rank(arg, entries, max_items);
        (!items.is_empty()).then_some(CompletionResult { start, items })
    }
}

/// Aggregates unique language server names from `status` with a concise status
/// detail (priority: failed > running > starting > untrusted > configured).
fn lsp_server_entries(status: &LspStatus) -> Vec<(String, String, String, Vec<String>)> {
    let mut details: BTreeMap<String, String> = BTreeMap::new();
    for (name, langs) in &status.configured {
        let detail = if langs.is_empty() {
            "configured".to_owned()
        } else {
            format!("configured ({})", langs.join(", "))
        };
        details.entry(name.clone()).or_insert(detail);
    }
    for key in &status.untrusted {
        details.insert(key.name.clone(), "untrusted".to_owned());
    }
    for key in &status.starting {
        details.insert(key.name.clone(), "starting".to_owned());
    }
    let mut running_counts: BTreeMap<&str, usize> = BTreeMap::new();
    for (key, buffers) in &status.running {
        *running_counts.entry(key.name.as_str()).or_insert(0) += *buffers;
    }
    for (name, buffers) in running_counts {
        let detail = if buffers == 0 {
            "running".to_owned()
        } else {
            let noun = if buffers == 1 { "buffer" } else { "buffers" };
            format!("running ({buffers} open {noun})")
        };
        details.insert(name.to_owned(), detail);
    }
    for (key, err) in &status.failed {
        let detail = if err.is_empty() {
            "failed".to_owned()
        } else {
            format!("failed: {err}")
        };
        details.insert(key.name.clone(), detail);
    }
    details
        .into_iter()
        .map(|(name, detail)| (name, String::new(), detail, Vec::new()))
        .collect()
}

fn plugin_state_detail(st: &PluginStatus) -> String {
    match st.state {
        PluginState::Idle => "idle".to_owned(),
        PluginState::Starting => "starting".to_owned(),
        PluginState::Running => "running".to_owned(),
        PluginState::Backoff { .. } => format!("backoff (crashes={})", st.crashes),
        PluginState::Quarantined => format!("quarantined (crashes={})", st.crashes),
    }
}
