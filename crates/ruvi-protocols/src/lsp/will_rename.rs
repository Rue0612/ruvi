//! Asks the servers what else changes when a file or folder is renamed
//! (`workspace/willRenameFiles`), such as the `mod` lines and paths that name
//! it. The question goes out before the rename, and the answer is edits to
//! text, never to files: see [`refactor`](super::refactor).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use lsp_types::{
    FileOperationFilter, FileOperationPatternKind, FileRename, RenameFilesParams,
    WillRenameFilesRequest,
};
use ruvi_core::path_util::moved_path;
use ruvi_core::tx::BufferVersion;

use super::client::LspClient;
use super::fanout::{self, Step};
use super::refactor::{REQUEST_TIMEOUT, RefactorOutcome, edit_outcome, fold_fallback};
use super::uri::path_to_uri;

/// The only kind of address that Ruvi has files of.
const FILE_SCHEME: &str = "file";

/// A rename about to happen. Both paths are absolute.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathRename {
    /// The path now.
    pub old: PathBuf,
    /// The path afterwards.
    pub new: PathBuf,
}

impl PathRename {
    /// Where `path` is after the rename, when that moves it.
    #[must_use]
    pub fn moved(&self, path: &Path) -> Option<PathBuf> {
        moved_path(path, &self.old, &self.new)
    }
}

/// Asks those of `clients` that want to know about `rename`. `versions` are
/// the buffer versions they have of the open files.
pub(super) async fn run(
    clients: Vec<Arc<LspClient>>,
    rename: &PathRename,
    versions: HashMap<PathBuf, BufferVersion>,
) -> RefactorOutcome {
    let (Some(old_uri), Some(new_uri)) = (path_to_uri(&rename.old), path_to_uri(&rename.new))
    else {
        return RefactorOutcome::Unsupported;
    };
    let is_dir = rename.old.is_dir();
    let clients = clients
        .into_iter()
        .filter(|client| {
            let mut filters = filters(client).iter();
            filters.any(|filter| covers(filter, &rename.old, is_dir))
        })
        .collect();
    let versions = Arc::new(versions);
    let params = RenameFilesParams::new(vec![FileRename::new(old_uri, new_uri)]);
    fanout::first_in_order(
        clients,
        |client| {
            let (params, versions) = (params.clone(), Arc::clone(&versions));
            async move { ask(&client, params, &versions).await }
        },
        RefactorOutcome::Unsupported,
        fold_fallback,
    )
    .await
}

async fn ask(
    client: &LspClient,
    params: RenameFilesParams,
    versions: &HashMap<PathBuf, BufferVersion>,
) -> Step<RefactorOutcome, RefactorOutcome> {
    let request = client.request::<WillRenameFilesRequest>(params);
    match tokio::time::timeout(REQUEST_TIMEOUT, request).await {
        Ok(Ok(edit)) => match edit_outcome(edit, client, versions) {
            found @ RefactorOutcome::Edit(_) => Step::Ready(found),
            other => Step::Fallback(other),
        },
        Ok(Err(err)) => {
            Step::Fallback(RefactorOutcome::Failed(format!("{}: {err}", client.name())))
        }
        Err(_) => Step::Fallback(RefactorOutcome::Failed(format!(
            "{} timed out",
            client.name()
        ))),
    }
}

/// The files and folders whose renames `client` wants to know about.
fn filters(client: &LspClient) -> &[FileOperationFilter] {
    let workspace = client.capabilities().workspace.as_ref();
    workspace
        .and_then(|workspace| workspace.file_operations.as_ref())
        .and_then(|operations| operations.will_rename.as_ref())
        .map_or(&[], |options| options.filters.as_slice())
}

fn covers(filter: &FileOperationFilter, path: &Path, is_dir: bool) -> bool {
    let pattern = &filter.pattern;
    let scheme = filter.scheme.as_deref().unwrap_or(FILE_SCHEME);
    let kind = match &pattern.matches {
        None => true,
        Some(FileOperationPatternKind::File) => !is_dir,
        Some(FileOperationPatternKind::Folder) => is_dir,
        Some(FileOperationPatternKind::Custom(_)) => false,
    };
    let options = pattern.options.as_ref();
    let any_case = options.and_then(|options| options.ignore_case) == Some(true);
    scheme == FILE_SCHEME
        && kind
        && if any_case {
            let path = PathBuf::from(path.to_string_lossy().to_lowercase());
            ruvi_core::glob_matches(&pattern.glob.to_lowercase(), &path)
        } else {
            ruvi_core::glob_matches(&pattern.glob, path)
        }
}

#[cfg(test)]
#[path = "will_rename_tests.rs"]
mod tests;
