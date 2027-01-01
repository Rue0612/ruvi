//! A rename in the file tree. The language servers say first what else changes
//! with it; then the file is renamed, and their edits follow the same path as
//! those of `grn`: unsaved, with a message that counts them.

use ruvi_protocols::lsp::refactor::RefactorOutcome;
use ruvi_protocols::lsp::will_rename::PathRename;

use crate::*;

/// Takes what the file tree asks for, or says it already did.
pub(crate) fn accept(
    request: HostRequest,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    config: &RuviConfig,
    services: &mut RuntimeServices,
) {
    match request {
        HostRequest::RenamePath {
            old_path: old,
            new_path: new,
        } => ask(&PathRename { old, new }, editor, modal, config, services),
        HostRequest::PathRenamed {
            old_path: old,
            new_path: new,
        } => follow(PathRename { old, new }, editor, modal, config, services),
        _ => {}
    }
}

/// Asks the servers about `rename`, or renames right away without one.
fn ask(
    rename: &PathRename,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    config: &RuviConfig,
    services: &mut RuntimeServices,
) {
    let asked = match services.lsp.as_mut() {
        Some(lsp) => lsp.ask_path_rename(editor, rename),
        None => Ok(false),
    };
    match asked {
        Ok(true) => {}
        Ok(false) => finish(
            rename,
            RefactorOutcome::Unsupported,
            editor,
            modal,
            config,
            services,
        ),
        Err(busy) => modal.set_status_message(Some(busy)),
    }
}

/// Renames once the servers answered. Returns whether the screen changed.
pub(crate) fn tick(
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    config: &RuviConfig,
    services: &mut RuntimeServices,
) -> bool {
    let answer = services.lsp.as_mut();
    let Some((rename, outcome)) = answer.and_then(lsp::sync::LspSync::take_path_rename) else {
        return false;
    };
    finish(&rename, outcome, editor, modal, config, services);
    true
}

fn finish(
    rename: &PathRename,
    outcome: RefactorOutcome,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    config: &RuviConfig,
    services: &mut RuntimeServices,
) {
    let Some(tree) = services.plugins.get_mut::<FileTree>() else {
        return;
    };
    if let Err(message) = tree.rename_entry(&rename.old, &rename.new) {
        modal.set_status_message(Some(message));
        return;
    }
    follow(rename.clone(), editor, modal, config, services);
    let message = services
        .lsp
        .as_ref()
        .and_then(|lsp| lsp.apply_path_rename(editor, rename, outcome));
    if message.is_some() {
        modal.set_status_message(message);
    }
}

/// Takes open files and what else names them along, after a rename or move
/// on disk.
fn follow(
    moved: PathRename,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    config: &RuviConfig,
    services: &mut RuntimeServices,
) {
    let PathRename {
        old: old_path,
        new: new_path,
    } = moved;
    editor.rename_open_buffer_path(&old_path, &new_path);
    if let Some(ref mut w) = services.watcher {
        let _ = w.unwatch_buffer_file(&old_path);
        let _ = w.watch_buffer_file(&new_path);
    }
    sync_buffer_services(editor, modal, services, config);
    super::tree::forget_problems(services, &old_path);
    super::buffers::invalidate_picker_paths(services, &[&old_path, &new_path]);
    services
        .plugin_events
        .push(PluginEvent::FileDidRename { old_path, new_path });
}

#[cfg(test)]
#[path = "path_rename_tests.rs"]
mod tests;
