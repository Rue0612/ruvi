//! The file tree among the services: what the host gives it.

use crate::app::buffers::redraw_wake;
use crate::*;
use ruvi_core::editor::FloatId;

/// Registers the file tree with a way to ask for a redraw and to list files.
pub(crate) fn register(
    plugins: &mut PluginHost,
    config: &RuviConfig,
    project_root: &std::path::Path,
    float_id: FloatId,
    wake_tx: &mpsc::SyncSender<AppEvent>,
) {
    if config.file_tree {
        plugins.register(file_tree::plugin_spec(
            project_root.to_path_buf(),
            float_id,
            config.have_nerd_font,
            redraw_wake(wake_tx.clone()),
            Arc::new(crate::file_index::list_files),
        ));
        super::side_panel::configure(config, plugins);
    }
}
