//! The file tree among the services: what the host gives it.

use crate::app::buffers::redraw_wake;
use crate::features::file_preview::{FilePreview, Subject};
use crate::features::file_tree::preview::Pane;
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
            Box::new(FilePreview::new(redraw_wake(wake_tx.clone()))),
        ));
        super::side_panel::configure(config, plugins);
    }
}

impl Pane for FilePreview {
    fn show(
        &mut self,
        root: &std::path::Path,
        file: Option<std::path::PathBuf>,
        editor: &EditorState,
        now: Instant,
    ) -> bool {
        let subject = file.map(|path| Subject::File { path, row: None });
        FilePreview::show(self, root, subject, editor, now)
    }

    fn wait(&self, now: Instant) -> Option<std::time::Duration> {
        FilePreview::wait(self, now)
    }

    fn draw(&self, grid: &mut CellGrid, area: ruvi_core::layout::Rect, theme: &UiTheme) {
        FilePreview::draw(self, grid, area, theme);
    }

    fn not_drawn(&self) {
        FilePreview::not_drawn(self);
    }

    fn wheel(&self, mouse: MouseEvent, lines: isize) -> bool {
        FilePreview::wheel(self, mouse, lines)
    }

    fn clear(&mut self) {
        FilePreview::clear(self);
    }
}

#[cfg(test)]
#[path = "tree_tests.rs"]
mod tests;
