//! The name each tab shows on the tabline.

use std::path::{Path, PathBuf};

use super::{EditorState, TabPage};

impl EditorState {
    /// The label of every tab, in display order: the label a plugin set, or
    /// the name of the file in the tab's current window. Files with the same
    /// name also show the directories that tell them apart (`core/lib.rs`).
    pub(super) fn tab_labels(&self) -> Vec<String> {
        let tabs: Vec<&TabPage> = self
            .tab_order
            .iter()
            .map(|tid| &self.tab_pages[tid])
            .collect();
        let paths: Vec<Option<&Path>> = tabs.iter().map(|tab| self.tab_path(tab)).collect();
        tabs.iter()
            .zip(&paths)
            .map(|(tab, path)| match (&tab.label, path) {
                (Some(label), _) => label.clone(),
                (None, Some(path)) => short_name(path, paths.iter().copied().flatten()),
                (None, None) => self
                    .windows
                    .get(&tab.active_window)
                    .and_then(|win| self.unsaved_name(win.buffer_id))
                    .unwrap_or("[No Name]")
                    .to_owned(),
            })
            .collect()
    }

    /// The file in `tab`'s current window, relative to the working directory
    /// when inside it. `None` for a tab whose label a plugin set.
    fn tab_path(&self, tab: &TabPage) -> Option<&Path> {
        if tab.label.is_some() {
            return None;
        }
        let win = self.windows.get(&tab.active_window)?;
        let path = self.buffers.get(&win.buffer_id)?.path()?;
        let cwd = self.statusline.cwd.as_deref();
        Some(
            cwd.and_then(|cwd| path.strip_prefix(cwd).ok())
                .unwrap_or(path),
        )
    }
}

/// The shortest end of `path` that no other path in `paths` also ends with.
fn short_name<'a>(path: &Path, paths: impl Iterator<Item = &'a Path>) -> String {
    let others: Vec<&Path> = paths.filter(|other| *other != path).collect();
    let mut name = PathBuf::new();
    for part in path.iter().rev() {
        name = if name.as_os_str().is_empty() {
            PathBuf::from(part)
        } else {
            Path::new(part).join(name)
        };
        if !others.iter().any(|other| other.ends_with(&name)) {
            break;
        }
    }
    name.to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(files: &[&str]) -> Vec<String> {
        let mut editor = EditorState::new();
        let mut settings = editor.statusline_settings().clone();
        settings.cwd = Some(PathBuf::from("/work/ruvi"));
        editor.set_statusline_settings(settings);
        for (index, file) in files.iter().enumerate() {
            if index > 0 {
                let _ = editor.new_tab();
            }
            editor.open_text("x", Some(PathBuf::from(file)));
        }
        editor.tab_labels()
    }

    #[test]
    fn a_tab_shows_only_the_file_name() {
        assert_eq!(
            labels(&["/work/ruvi/crates/core/lib.rs", "/etc/hosts"]),
            ["lib.rs", "hosts"]
        );
    }

    #[test]
    fn files_with_the_same_name_show_what_tells_them_apart() {
        assert_eq!(
            labels(&[
                "/work/ruvi/core/src/lib.rs",
                "/work/ruvi/tui/src/lib.rs",
                "/work/ruvi/tui/tests/lib.rs",
                "/work/ruvi/lib.rs",
                "/work/ruvi/main.rs",
            ]),
            [
                "core/src/lib.rs",
                "tui/src/lib.rs",
                "tests/lib.rs",
                "lib.rs",
                "main.rs"
            ]
        );
    }

    #[test]
    fn a_file_in_two_tabs_keeps_its_short_name() {
        let file = "/work/ruvi/core/lib.rs";
        assert_eq!(labels(&[file, file]), ["lib.rs", "lib.rs"]);
    }

    #[test]
    fn a_plugin_label_and_an_unnamed_buffer_have_no_path() {
        let mut editor = EditorState::new();
        let tab = editor.new_tab();
        assert!(editor.set_tab_label(tab, Some("lib.rs".to_owned())));
        editor.open_text("x", Some(PathBuf::from("core/lib.rs")));
        assert_eq!(editor.tab_labels(), ["[No Name]", "lib.rs"]);
    }
}
