//! What the Git commands put on screen: who wrote a line, and an earlier text
//! of a file beside it.

use compact_str::CompactString;

use super::diagnostics::FloatMode;
use super::{BufferId, EditorState, FloatInk, SplitAxis, WindowId};
use crate::git_signs::blame::{NOT_COMMITTED, ago};
use crate::git_signs::{BlameCommit, DiffBase};

/// An earlier text of a file shown beside it.
#[derive(Clone, Copy, Debug)]
pub(super) struct GitDiff {
    /// The read-only buffer with that text, and its window.
    view: BufferId,
    view_window: WindowId,
    /// The file, and its window.
    file: BufferId,
    file_window: WindowId,
    /// Whether that window wrapped its lines before.
    wrap: bool,
}

impl EditorState {
    /// Shows in a float who last changed a line.
    pub fn open_blame_float(&mut self, commit: Option<&BlameCommit>) {
        let lines = match commit {
            Some(commit) => vec![
                format!("{} {}, {}", commit.id, commit.author, ago(commit.time)),
                commit.summary.clone(),
            ],
            None => vec![NOT_COMMITTED.to_owned()],
        };
        let lines = lines.into_iter().map(|line| (FloatInk::Plain, line));
        self.open_float("Blame".to_owned(), lines.collect(), None, FloatMode::Normal);
    }

    /// Shows `text`, the file of the active window as `base` has it, at its
    /// left, and compares both. The cursor stays in the file.
    pub fn open_git_diff(&mut self, base: DiffBase, text: &str) {
        self.close_git_diff();
        let file_window = self.active_window;
        let file = self.active_buffer_id();
        let buf = self.active_buffer();
        let filetype = self.buffer_filetype(file, buf);
        let name = buf.path().map(|path| path.display().to_string());
        let label = match base {
            DiffBase::Index => "index",
            DiffBase::Head => "HEAD",
        };
        let name = format!("{} ({label})", name.unwrap_or_default());

        let view = self.add_unsaved(text);
        self.set_scratch(view);
        self.set_unsaved_name(view, Some(CompactString::from(name)));
        if let Some(buf) = self.buffers.get_mut(&view) {
            buf.set_readonly(true);
            buf.set_filetype(filetype.map(CompactString::from));
        }
        // Side by side, the lines of both sides stay level without wrapping.
        let wrap = self.set_wrap(file_window, false);
        let view_window = self.split_active(SplitAxis::Vertical, false);
        self.switch_buffer(view);
        self.enable_diff_pair(view_window, file_window);
        self.focus_window(file_window);
        self.git_diff = Some(GitDiff {
            view,
            view_window,
            file,
            file_window,
            wrap,
        });
    }

    /// Closes the earlier text a Git diff shows. Returns whether there was
    /// one.
    pub fn close_git_diff(&mut self) -> bool {
        let Some(diff) = self.git_diff.take() else {
            return false;
        };
        for window in [diff.file_window, diff.view_window] {
            if let Some(win) = self.windows.get_mut(&window) {
                win.diff_mode = false;
                win.scrollbind = false;
            }
        }
        self.set_wrap(diff.file_window, diff.wrap);
        // The only window left would stay, empty: then the text stays in it.
        let only = self.windows.len() == 1 && self.windows.contains_key(&diff.view_window);
        if !only {
            self.close_file(diff.view);
        }
        self.refresh_diff_cache();
        true
    }

    /// Sets whether `window` wraps, keeping the focus where it is. Returns
    /// whether it wrapped before.
    fn set_wrap(&mut self, window: WindowId, wrap: bool) -> bool {
        let Some(mut options) = self.windows.get(&window).map(|w| w.options.clone()) else {
            return wrap;
        };
        let before = std::mem::replace(&mut options.wrap, wrap);
        let active = self.active_window;
        if self.focus_window(window) {
            self.set_window_options(options);
            self.focus_window(active);
        }
        before
    }

    /// Ends a Git diff once one of its two sides is gone. Returns whether it
    /// did.
    pub(crate) fn tidy_git_diff(&mut self) -> bool {
        let shows = |window: WindowId, buffer: BufferId| {
            let win = self.windows.get(&window);
            win.is_some_and(|win| win.buffer_id == buffer && win.diff_mode)
        };
        let broken = self.git_diff.is_some_and(|diff| {
            !shows(diff.view_window, diff.view) || !shows(diff.file_window, diff.file)
        });
        broken && self.close_git_diff()
    }
}
