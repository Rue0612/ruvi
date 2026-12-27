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
use ruvi_protocols::plugin::{
    PERMISSION_DENIED, TabFocusParams, TabOpenParams, TabOpenResult, TabRef,
};

use super::roots::{Root, from_real};

/// Why `tab/focus` is refused.
const NOT_YOURS: &str = "no open tab of this plugin has that id";

/// Capabilities and filesystem boundaries of the plugin calling `tab/open`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct TabOpenScope<'a> {
    /// Name of the calling plugin (stored as `TabContext::owner_plugin`).
    pub(crate) plugin: &'a str,
    /// Editor's default project root.
    pub(crate) project_root: &'a Root,
    /// Calling plugin's private data directory.
    pub(crate) plugin_data_dir: &'a Root,
    /// Whether the calling plugin may open verified worktrees of `project_root`.
    pub(crate) can_access_worktrees: bool,
}

/// Returns `true` when `granted` allows a plugin to open tabs rooted at
/// verified git worktrees of the active project.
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
pub(crate) fn open(
    editor: &mut EditorState,
    tabs: &mut TabContextMap,
    scope: TabOpenScope<'_>,
    params: &TabOpenParams,
) -> Result<TabOpenResult, ResponseError> {
    let named = Path::new(&params.root);
    let canonical_root = validate_tab_root(
        &from_real(named, [scope.project_root, scope.plugin_data_dir]),
        scope.project_root.real(),
        scope.plugin_data_dir.real(),
        scope.can_access_worktrees,
    )
    .map_err(|err| tab_root_error_to_rpc(&err, named))?;

    let title = params
        .title
        .as_deref()
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned);

    let previous_tab = editor.active_tab_id();
    let tab_id = editor.new_tab();
    let _ = editor.set_tab_label(tab_id, title.clone());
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
        buffer: None,
    })
}

/// Serves `tab/focus`: goes to a tab `plugin` opened.
///
/// # Errors
///
/// [`PERMISSION_DENIED`] when the tab is closed or not the plugin's.
pub(crate) fn focus(
    editor: &mut EditorState,
    tabs: &TabContextMap,
    plugin: &str,
    params: TabFocusParams,
) -> Result<(), ResponseError> {
    let tab = TabId(params.tab.0);
    let owner = tabs.get(tab).and_then(|t| t.owner_plugin.as_deref());
    if owner != Some(plugin) || !editor.tabs().contains_key(&tab) {
        return Err(ResponseError::new(PERMISSION_DENIED, NOT_YOURS));
    }
    let _ = editor.switch_tab(tab);
    Ok(())
}

#[cfg(test)]
/// Returns the active tab's root when recorded in `tabs`, falling back to
/// `default_root`.
#[must_use]
pub(crate) fn effective_root<'a>(
    tabs: &'a TabContextMap,
    active_tab: ruvi_core::editor::TabId,
    default_root: &'a Path,
) -> &'a Path {
    tabs.effective_root(active_tab, default_root)
}

/// The roots of the tabs `plugin` opened (for `editor/open` boundary
/// checks). The user's own tabs open no folder.
pub(crate) fn tab_roots(tabs: &TabContextMap, plugin: &str) -> impl Iterator<Item = PathBuf> {
    let own = tabs
        .iter()
        .filter(move |(_, tab)| tab.owner_plugin.as_deref() == Some(plugin));
    own.map(|(_, tab)| tab.root.clone())
}

/// Gives a file opened from a plugin's tab that tab's root, when the file is
/// inside it: the file tree and the picker stay where the user was. The tab
/// is the user's, so the plugin gets no rights over it.
pub(crate) fn follow_opened_files(tabs: &mut TabContextMap, editor: &EditorState) {
    for (&tab, windows) in editor.tabs() {
        if tabs.contains(tab) {
            continue;
        }
        let from = editor.tab_opened_from(tab).and_then(|from| tabs.get(from));
        let file = windows
            .first()
            .and_then(|&win| editor.buffer(editor.window(win)?.buffer_id)?.path());
        if let (Some(from), Some(file)) = (from, file)
            && file.starts_with(&from.root)
        {
            let context = TabContext {
                root: from.root.clone(),
                title: None,
                owner_plugin: None,
            };
            tabs.insert(tab, context);
        }
    }
}

/// Removes entries from `tabs` for tabs that have been closed in `editor`.
pub(crate) fn prune_closed_tabs(tabs: &mut TabContextMap, editor: &EditorState) {
    let open = editor.tabs();
    tabs.retain(|tab_id, _| open.contains_key(&tab_id));
}

/// Removes all tab contexts owned by `plugin`.
pub(crate) fn drop_plugin_tabs(tabs: &mut TabContextMap, plugin: &str) {
    let _ = tabs.remove_by_owner(plugin);
}

/// The answer to a plugin that asked for the folder it calls `named`.
fn tab_root_error_to_rpc(err: &TabRootError, named: &Path) -> ResponseError {
    let named = named.to_path_buf();
    let (code, err) = match err {
        TabRootError::NotADirectory(_) => (
            error_codes::INVALID_PARAMS,
            TabRootError::NotADirectory(named),
        ),
        TabRootError::PermissionDenied(_) => {
            (PERMISSION_DENIED, TabRootError::PermissionDenied(named))
        }
    };
    ResponseError::new(code, err.to_string())
}

#[cfg(test)]
#[path = "tabs_tests.rs"]
mod tests;
