//! Keeps a feature's root in step with the active tab.
//!
//! A plugin can open a tab on another root (`tab/open`, for example an
//! agent's git worktree). The host passes that root to features as
//! [`super::PluginContext::tab_root`]; the file tree and the picker use
//! [`TabRootFollower`] to switch to it, and back to the project root on an
//! ordinary tab.

use std::path::{Path, PathBuf};

/// The project root a feature was created with and the tab root it last
/// followed.
#[derive(Debug)]
pub struct TabRootFollower {
    /// Root of ordinary tabs: the project the editor started in.
    home: PathBuf,
    /// Plugin tab root last followed; `None` while on an ordinary tab.
    followed: Option<PathBuf>,
}

impl TabRootFollower {
    /// Starts on an ordinary tab rooted at `home`.
    #[must_use]
    pub const fn new(home: PathBuf) -> Self {
        Self {
            home,
            followed: None,
        }
    }

    /// Records that the active tab's root is `tab_root` (`None` for an
    /// ordinary tab). Returns the root the feature must switch to when it
    /// changed since the last call, and `None` when it stays put, so a
    /// feature keeps a root the user navigated to within the same tab.
    pub fn follow(&mut self, tab_root: Option<&Path>) -> Option<PathBuf> {
        if self.followed.as_deref() == tab_root {
            return None;
        }
        self.followed = tab_root.map(Path::to_path_buf);
        Some(tab_root.unwrap_or(&self.home).to_path_buf())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Switching to a plugin tab and back yields its root, then the project
    /// root, and nothing while the tab stays the same.
    #[test]
    fn follows_tab_changes_only() {
        let mut follower = TabRootFollower::new(PathBuf::from("/project"));
        assert_eq!(follower.follow(None), None);
        let worktree = Path::new("/data/worktrees/agent");
        assert_eq!(
            follower.follow(Some(worktree)),
            Some(worktree.to_path_buf())
        );
        assert_eq!(follower.follow(Some(worktree)), None);
        assert_eq!(follower.follow(None), Some(PathBuf::from("/project")));
    }
}
