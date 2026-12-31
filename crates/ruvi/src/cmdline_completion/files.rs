//! File names: those on the disk, and the open ones for `:b`.

use std::path::{Path, PathBuf};

use ruvi_modal::{CompletionContext, CompletionResult};

use super::{Args, ExCompleter, find_command};

/// Most entries read from one directory while completing a path.
const MAX_DIR_ENTRIES: usize = 5000;

impl ExCompleter {
    /// The files `:b` can go to, once its argument is being typed.
    pub(super) fn open_files(
        &self,
        line: &str,
        cx: &CompletionContext<'_>,
    ) -> Option<CompletionResult> {
        let trimmed = line.trim_start();
        let (name, arg) = trimmed.split_once(char::is_whitespace)?;
        if find_command(name)?.args != Args::OpenFile {
            return None;
        }
        let arg = arg.trim_start();
        let entries = cx.editor.listed_buffer_ids().filter_map(|id| {
            let path = cx.editor.buffer(id)?.path()?;
            let shown = ruvi_core::project::shown_from_cwd(path)
                .display()
                .to_string();
            Some((shown, String::new(), String::new(), Vec::new()))
        });
        let items = self.rank(arg, entries, cx.max_items);
        let start = line.len() - arg.len();
        (!items.is_empty()).then_some(CompletionResult { start, items })
    }

    pub(super) fn files(
        &self,
        arg: &str,
        start: usize,
        max_items: usize,
    ) -> Option<CompletionResult> {
        let (dir_part, name_part) = match arg.rfind('/') {
            Some(i) => (&arg[..=i], &arg[i + 1..]),
            None => ("", arg),
        };
        let dir = expand_dir(dir_part);
        let show_hidden = name_part.starts_with('.');
        let mut entries: Vec<(String, String, String, Vec<String>)> = Vec::new();
        for entry in std::fs::read_dir(&dir)
            .ok()?
            .flatten()
            .take(MAX_DIR_ENTRIES)
        {
            let mut name = entry.file_name().to_string_lossy().into_owned();
            if !show_hidden && name.starts_with('.') {
                continue;
            }
            let is_dir = entry.file_type().is_ok_and(|t| t.is_dir())
                || (entry.file_type().is_ok_and(|t| t.is_symlink()) && entry.path().is_dir());
            let detail = if is_dir { "directory" } else { "" };
            if is_dir {
                name.push('/');
            }
            entries.push((name, String::new(), detail.to_owned(), Vec::new()));
        }
        // Directories first when nothing narrows the list.
        if name_part.is_empty() {
            entries.sort_by(|a, b| {
                (a.2.is_empty(), a.0.to_lowercase()).cmp(&(b.2.is_empty(), b.0.to_lowercase()))
            });
        }
        let name_start = start + dir_part.len();
        let items = self.rank(name_part, entries.into_iter(), max_items);
        (!items.is_empty()).then_some(CompletionResult {
            start: name_start,
            items,
        })
    }
}

/// The directory a typed path prefix points at (`~/` is the home directory).
fn expand_dir(dir_part: &str) -> PathBuf {
    if dir_part.is_empty() {
        return PathBuf::from(".");
    }
    if let Some(rest) = dir_part.strip_prefix("~/")
        && let Some(home) = std::env::var_os("HOME")
    {
        return Path::new(&home).join(rest);
    }
    PathBuf::from(dir_part)
}
