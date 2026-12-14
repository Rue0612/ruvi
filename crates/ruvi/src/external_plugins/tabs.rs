//! Host handler for plugin `tab/open` requests and per-tab root helpers.
//!
//! External plugins with the `ui` capability can open a tab rooted at an
//! allowed directory (`plugin_data_dir`, `project_root`, or — when granted
//! `git-write` or `project-read` — a verified git worktree of `project_root`).
//! The tab's root is stored in [`TabContextMap`] so the file tree, picker,
//! LSP sync, and `editor/open` can query it without modifying `ruvi-core`'s
//! layout tree.

use std::path::{Path, PathBuf};

use ruvi_core::editor::{EditorState, TabId};
use ruvi_core::plugin_api::Capability;
use ruvi_core::tab_context::{TabContext, TabContextMap, TabRootError, validate_tab_root};
use ruvi_protocols::jsonrpc::{ResponseError, error_codes};
use ruvi_protocols::plugin::{PERMISSION_DENIED, TabOpenParams, TabOpenResult, TabRef};

/// Capabilities and filesystem boundaries of the plugin calling `tab/open`.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "wired into Externals in Wave 3")
)]
#[derive(Clone, Copy, Debug)]
pub(crate) struct TabOpenScope<'a> {
    /// Name of the calling plugin (stored as `TabContext::owner_plugin`).
    pub(crate) plugin: &'a str,
    /// Editor's default project root.
    pub(crate) project_root: &'a Path,
    /// Calling plugin's private data directory.
    pub(crate) plugin_data_dir: &'a Path,
    /// Whether the calling plugin may open verified worktrees of `project_root`.
    pub(crate) can_access_worktrees: bool,
}

/// Returns `true` when `granted` allows a plugin to open tabs rooted at
/// verified git worktrees of the active project.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "wired into Externals in Wave 3")
)]
#[must_use]
pub(crate) fn can_access_worktrees(granted: &[Capability]) -> bool {
    granted.contains(&Capability::GitWrite) || granted.contains(&Capability::ProjectRead)
}

/// Serves a plugin `tab/open` call.
///
/// Validates `params.root` against `scope`, opens a new tabpage in `editor`
/// (preserving the active tab when `params.focus` is `false`), records the
/// tab's [`TabContext`] in `tabs`, and returns [`TabOpenResult`].
///
/// # Errors
///
/// - [`error_codes::INVALID_PARAMS`] when `params.root` is empty, missing, or
///   not a directory.
/// - [`PERMISSION_DENIED`] when `params.root` falls outside the allowed
///   boundaries for `scope`.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "wired into Externals in Wave 3")
)]
pub(crate) fn open(
    editor: &mut EditorState,
    tabs: &mut TabContextMap,
    scope: TabOpenScope<'_>,
    params: &TabOpenParams,
) -> Result<TabOpenResult, ResponseError> {
    let canonical_root = validate_tab_root(
        Path::new(&params.root),
        scope.project_root,
        scope.plugin_data_dir,
        scope.can_access_worktrees,
    )
    .map_err(|err| tab_root_error_to_rpc(&err))?;

    let title = params
        .title
        .as_deref()
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned);

    let previous_tab = editor.active_tab_id();
    let tab_id = editor.new_tab();
    if !params.focus {
        let _ = editor.switch_tab(previous_tab);
    }

    tabs.insert(
        tab_id,
        TabContext {
            root: canonical_root,
            title,
            owner_plugin: Some(scope.plugin.to_owned()),
        },
    );

    Ok(TabOpenResult {
        tab: TabRef(tab_id.0),
    })
}

/// Returns the active tab's root when recorded in `tabs`, falling back to
/// `default_root`.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "wired into FileTree/Picker/LspSync in Wave 3")
)]
#[must_use]
pub(crate) fn effective_root<'a>(
    tabs: &'a TabContextMap,
    active_tab: TabId,
    default_root: &'a Path,
) -> &'a Path {
    tabs.effective_root(active_tab, default_root)
}

/// Returns every distinct root recorded across open plugin tabs (for
/// `editor/open` boundary checks).
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "wired into editor/open in Wave 3")
)]
#[must_use]
pub(crate) fn all_tab_roots(tabs: &TabContextMap) -> Vec<PathBuf> {
    tabs.all_roots()
}

/// Removes entries from `tabs` for tabs that have been closed in `editor`.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "wired into event loop in Wave 3")
)]
pub(crate) fn prune_closed_tabs(tabs: &mut TabContextMap, editor: &EditorState) {
    let open = editor.tabs();
    tabs.retain(|tab_id, _| open.contains_key(&tab_id));
}

/// Removes all tab contexts owned by `plugin`.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "wired into Externals cleanup in Wave 3")
)]
pub(crate) fn drop_plugin_tabs(tabs: &mut TabContextMap, plugin: &str) {
    let _ = tabs.remove_by_owner(plugin);
}

fn tab_root_error_to_rpc(err: &TabRootError) -> ResponseError {
    match err {
        TabRootError::NotADirectory(_) => {
            ResponseError::new(error_codes::INVALID_PARAMS, err.to_string())
        }
        TabRootError::PermissionDenied(_) => ResponseError::new(PERMISSION_DENIED, err.to_string()),
    }
}

#[cfg(test)]
#[path = "tabs_tests.rs"]
mod tests;
