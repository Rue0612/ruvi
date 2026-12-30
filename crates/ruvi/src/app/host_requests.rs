//! Executing [`HostRequest`]s emitted by built-in plugins and features.

use super::services::finish_open_file;
use crate::*;

pub(crate) fn apply_host_requests(
    requests: Vec<HostRequest>,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    config: &RuviConfig,
    grid: &mut CellGrid,
    services: &mut RuntimeServices,
) {
    for request in requests {
        match request {
            HostRequest::OpenFile(path) => match editor.open_file(&path) {
                Ok(_) => finish_open_file(editor, modal, config, grid, services),
                Err(err) => modal.show_error(err.to_string()),
            },
            HostRequest::GoToTab(tab) => {
                if editor.switch_tab(tab) {
                    modal.exit_visual_on_focus_change();
                    finish_open_file(editor, modal, config, grid, services);
                }
            }
            HostRequest::CloseTab { tab, save } => {
                super::open_list::close(tab, save, editor, modal, config, grid, services);
            }
            HostRequest::OpenFileAt { path, row, col } => match editor.open_file(&path) {
                Ok(_) => {
                    let pos = editor
                        .active_buffer()
                        .point_to_char(ruvi_core::coords::BufferPoint::new(BufferRow(row), col));
                    editor.set_cursor(pos);
                    finish_open_file(editor, modal, config, grid, services);
                }
                Err(err) => modal.show_error(err.to_string()),
            },
            HostRequest::OpenPending { target, map } => {
                super::pending::go_to(&target, map, editor, grid, services);
                sync_buffer_services(editor, modal, services, config);
            }
            HostRequest::RevealInTree(path) => {
                if config.file_tree {
                    services.plugins.load(file_tree::PLUGIN_NAME);
                    if let Some(tree) = services.plugins.get_mut::<FileTree>() {
                        let root = services.externals.as_ref();
                        tree.follow_tab_root(root.and_then(|ext| ext.active_tab_root(editor)));
                        tree.reveal(&path);
                    }
                } else {
                    modal.set_status_message(Some("The file tree is turned off".to_owned()));
                }
            }
            HostRequest::Yank(text) => {
                editor.yank_to_register(
                    None,
                    RegisterEntry {
                        text,
                        kind: RegisterKind::Charwise,
                        block_width: None,
                    },
                );
                // A path yanked by a plugin is not a `TextYankPost`.
                let _ = editor.take_yank_event();
            }
            HostRequest::SetBreakpoint {
                buffer,
                row,
                breakpoint,
            } => editor.set_breakpoint(buffer, row, Some(breakpoint)),
            HostRequest::Copy(text) => {
                let done = services.copier.copy(text);
                modal.set_status_message(Some(done));
            }
            HostRequest::Message(msg) => modal.set_status_message(Some(msg)),
            chosen @ (HostRequest::GoToLine { .. }
            | HostRequest::Help(_)
            | HostRequest::CommandLine(_)
            | HostRequest::Run(_)) => {
                super::search_lists::accept(chosen, editor, modal, config, grid, services);
            }
            HostRequest::PathRenamed { old_path, new_path } => {
                editor.rename_open_buffer_path(&old_path, &new_path);
                if let Some(ref mut w) = services.watcher {
                    let _ = w.unwatch_buffer_file(&old_path);
                    let _ = w.watch_buffer_file(&new_path);
                }
                sync_buffer_services(editor, modal, services, config);
                crate::app::buffers::invalidate_picker_paths(services, &[&old_path, &new_path]);
                services
                    .plugin_events
                    .push(PluginEvent::FileDidRename { old_path, new_path });
            }
            HostRequest::PathRemoved(path) => {
                if let Some(ref mut w) = services.watcher {
                    let _ = w.unwatch_buffer_file(&path);
                }
                crate::app::buffers::invalidate_picker_paths(services, &[&path]);
            }
        }
    }
}
