//! `file_tree_layout` and `file_tree_width`: where the file tree shows.

use serde::{Deserialize, Serialize};

use super::RuviConfig;

/// Columns of the sidebar until it is dragged.
pub const FILE_TREE_WIDTH: u16 = 35;

/// Where the file tree shows (`file_tree_layout`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FileTreeLayout {
    /// A box over the dimmed editor.
    #[default]
    Float,
    /// A column at the left, with the code in sight.
    Sidebar,
    /// The box, wider, with the selected file's text beside the list.
    Preview,
}

impl RuviConfig {
    /// The sidebar's width, when the tree is set to be one.
    #[must_use]
    pub fn file_tree_sidebar(&self) -> Option<u16> {
        (self.file_tree_layout == FileTreeLayout::Sidebar).then_some(self.file_tree_width)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sidebar_is_asked_for_by_name() {
        #[derive(Deserialize)]
        struct Wrap {
            layout: FileTreeLayout,
        }
        assert_eq!(RuviConfig::default().file_tree_sidebar(), None);
        let wrap: Wrap = toml::from_str("layout = \"sidebar\"").unwrap();
        let config = RuviConfig {
            file_tree_layout: wrap.layout,
            file_tree_width: 40,
            ..RuviConfig::default()
        };
        assert_eq!(config.file_tree_sidebar(), Some(40));
        let wrap: Wrap = toml::from_str("layout = \"preview\"").unwrap();
        assert_eq!(wrap.layout, FileTreeLayout::Preview);
    }
}
