//! Renames the entry that the user named anew, when the host says so.

use std::fs;
use std::path::Path;

use super::FileTree;

impl FileTree {
    /// Renames `old` to `new` on disk and selects it.
    ///
    /// # Errors
    /// The message that the tree now shows, when nothing was renamed.
    pub fn rename_entry(&mut self, old: &Path, new: &Path) -> Result<(), String> {
        // Time may have passed since the user wrote the name.
        let renamed = if new.symlink_metadata().is_ok() {
            Err(format!("Target already exists: {}", new.display()))
        } else {
            fs::rename(old, new).map_err(|err| format!("Rename failed: {err}"))
        };
        if let Err(message) = renamed {
            let _ = self.set_error(message.clone());
            return Err(message);
        }
        self.remap_tracked_paths(old, new);
        self.refresh();
        self.select_path(new);
        let name = new.file_name().unwrap_or(new.as_os_str());
        self.set_notice(format!("Renamed to {}", name.display()));
        Ok(())
    }
}
