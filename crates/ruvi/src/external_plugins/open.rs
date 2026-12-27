//! `editor/open`: opens a file from an external plugin with path boundary
//! enforcement, target window placement, and safe cursor positioning.
//!
//! Capabilities (`[Ui, ProjectRead]`) are enforced by the plugin host before
//! the call reaches this module, and by `PluginUi::jump` for a flow card, whose
//! own call needs only `Ui`. Here we additionally enforce the filesystem
//! path boundary so a plugin cannot open arbitrary files outside its allowed
//! roots unless the user already has that file open in a buffer.

use std::path::{Path, PathBuf};

use ruvi_core::buffer::Buffer;
use ruvi_core::coords::CharIdx;
use ruvi_core::editor::{BufferId, EditorState};
use ruvi_core::layout::SplitAxis;
use ruvi_core::placement::{WindowKind, WindowOpen};
use ruvi_core::plugin_api::Capability;
use ruvi_core::sandbox::metadata_without_links;
use ruvi_protocols::jsonrpc::{ResponseError, error_codes};
use ruvi_protocols::plugin::{
    BufferRef, EditorOpenParams, EditorOpenResult, OpenTarget, PERMISSION_DENIED,
};

use super::invalid;
use super::roots::{Root, lead};

fn permission_denied(message: impl Into<String>) -> ResponseError {
    ResponseError::new(PERMISSION_DENIED, message)
}

/// What the user reads when a flow card of `plugin` may not open its file.
pub(super) fn card_refused(plugin: &str) -> String {
    let needed = Capability::ProjectRead;
    format!("Plugin {plugin} can't open the file of this card: it needs the `{needed}` permission")
}

fn io_failed(err: impl std::fmt::Display) -> ResponseError {
    ResponseError::new(
        error_codes::REQUEST_FAILED,
        format!("cannot open file: {err}"),
    )
}

/// Resolves and validates `path`, returning `(canonical_path, existing_buffer_id)`.
fn resolve_and_authorize(
    editor: &EditorState,
    raw_path: &str,
    project_root: Option<&Path>,
    allowed_roots: &[Root],
) -> Result<(PathBuf, Option<BufferId>), ResponseError> {
    if raw_path.is_empty() {
        return Err(invalid("path must not be empty"));
    }
    if raw_path.contains('\0') {
        return Err(invalid("path must not contain NUL bytes"));
    }

    let raw = Path::new(raw_path);
    let candidate = if raw.is_absolute() {
        raw.to_path_buf()
    } else {
        let base = project_root
            .map(Path::to_path_buf)
            .or_else(|| std::env::current_dir().ok())
            .ok_or_else(|| invalid("cannot resolve relative path without a project root"))?;
        base.join(raw)
    };

    let outside = || permission_denied(format!("path `{raw_path}` is outside allowed roots"));
    let allowed = |real: &Path| allowed_roots.iter().any(|root| root.holds(real));
    // Whether something is there is not for the plugin to know.
    let real = lead(&candidate, allowed_roots)
        .map(|led| led.real)
        .or_else(|| opened_as(editor, &candidate))
        .ok_or_else(outside)?;
    let existing = find_open_buffer(editor, &real);
    if existing.is_none() && !allowed(&real) {
        return Err(outside());
    }

    let meta = metadata_without_links(&real).map_err(|err| match err.kind() {
        std::io::ErrorKind::NotFound => invalid(format!("file does not exist: {raw_path}")),
        std::io::ErrorKind::PermissionDenied => {
            permission_denied(format!("cannot access path: {raw_path}"))
        }
        _ => invalid(format!("invalid path `{raw_path}`: {err}")),
    })?;
    if meta.is_dir() {
        return Err(invalid(format!("cannot open a directory: {raw_path}")));
    }
    if !meta.is_file() {
        return Err(invalid(format!("path is not a regular file: {raw_path}")));
    }

    Ok((real, existing))
}

/// The file of the buffer that the user opened by this very `path`.
fn opened_as(editor: &EditorState, path: &Path) -> Option<PathBuf> {
    let mut buffers = editor.buffer_ids().filter_map(|id| editor.buffer(id));
    let named = |own: &PathBuf| std::path::absolute(own).is_ok_and(|own| own == path);
    let buffer = buffers.find(|buf| buf.path().is_some_and(named))?;
    Some(buffer.same_real_path().ok()??.to_path_buf())
}

/// Finds an already-open buffer matching `canonical` by OS file identity or
/// canonicalized path, unless that leads to another file since it was opened.
fn find_open_buffer(editor: &EditorState, canonical: &Path) -> Option<BufferId> {
    let target_identity = ruvi_core::io::file_identity(canonical).ok();
    for id in editor.buffer_ids() {
        let Some(buf) = editor.buffer(id) else {
            continue;
        };
        if target_identity.is_some() && buf.file_identity() == target_identity {
            return Some(id);
        }
        if buf.same_real_path().is_ok()
            && let Some(path) = buf.path()
            && std::fs::canonicalize(path).ok().as_deref() == Some(canonical)
        {
            return Some(id);
        }
    }
    None
}

/// Character length of `line_idx` excluding its trailing line break.
pub(crate) fn line_content_chars(buf: &Buffer, line_idx: usize) -> usize {
    let rope = buf.rope();
    if line_idx >= rope.len_lines() {
        return 0;
    }
    let slice = rope.line(line_idx);
    let mut len = slice.len_chars();
    if len > 0 && slice.char(len - 1) == '\n' {
        len -= 1;
        if len > 0 && slice.char(len - 1) == '\r' {
            len -= 1;
        }
    }
    len
}

/// Moves the active window's cursor to `(line, col)` clamped to `buf_id`'s bounds.
fn apply_cursor_position(
    editor: &mut EditorState,
    buf_id: BufferId,
    line: Option<usize>,
    col: Option<usize>,
) {
    if line.is_none() && col.is_none() {
        return;
    }
    let Some(buf) = editor.buffer(buf_id) else {
        return;
    };
    let rope = buf.rope();
    if rope.len_chars() == 0 {
        editor.set_cursor(CharIdx(0));
        return;
    }
    let last_line = if rope.char(rope.len_chars() - 1) == '\n' {
        rope.len_lines().saturating_sub(2)
    } else {
        rope.len_lines().saturating_sub(1)
    };
    let target_line = if let Some(l) = line {
        l.min(last_line)
    } else {
        let cur = editor.cursor().0.min(rope.len_chars());
        rope.char_to_line(cur).min(last_line)
    };
    let max_col = line_content_chars(buf, target_line);
    let target_col = col.unwrap_or(0).min(max_col);
    let char_idx = CharIdx(rope.line_to_char(target_line) + target_col);
    editor.set_cursor(char_idx);
}

/// `editor/open`: goes to a file's tab, or opens it in a new tab or a split.
/// An open file keeps the tab it has.
///
/// Relative paths are resolved against `project_root`. The canonical path must
/// fall within `allowed_roots` (typically `[project_root, plugin_data_dir,
/// ...tab_roots]`) or match an already-open buffer.
///
/// # Errors
/// - `INVALID_PARAMS` for an empty/invalid path, missing file, or directory.
/// - `PERMISSION_DENIED` when the canonical path escapes `allowed_roots` and is
///   not already open in the editor.
/// - `REQUEST_FAILED` when reading the file fails.
pub fn handle_editor_open(
    editor: &mut EditorState,
    params: &EditorOpenParams,
    project_root: Option<&Path>,
    allowed_roots: &[Root],
) -> Result<EditorOpenResult, ResponseError> {
    let (canonical, existing) =
        resolve_and_authorize(editor, &params.path, project_root, allowed_roots)?;

    let splits = editor.window_placement().mode_for(WindowKind::Split) == WindowOpen::Split;
    let target = match params.target {
        // The user decides whether the screen is divided.
        OpenTarget::Split if !splits => OpenTarget::Tab,
        target => target,
    };
    // By the resolved path, whatever it leads to by now.
    let opened = |editor: &mut EditorState| match existing {
        Some(id) => Ok(id),
        None => editor
            .open_real_file_hidden(&canonical)
            .map_err(|err| io_failed(err.for_plugin())),
    };
    let buf_id = match target {
        OpenTarget::Current => {
            let id = opened(editor)?;
            editor.go_to_buffer(id);
            apply_cursor_position(editor, id, params.line, params.col);
            id
        }
        OpenTarget::Tab => {
            let id = opened(editor)?;
            let orig_window = editor.active_window_id();
            editor.go_to_tab_of(id);
            apply_cursor_position(editor, id, params.line, params.col);
            if !params.focus {
                editor.focus_window(orig_window);
            }
            id
        }
        OpenTarget::Split => {
            let id = opened(editor)?;
            let orig_window = editor.active_window_id();
            let _ = editor.split_active(SplitAxis::Vertical, editor.splitright());
            editor.switch_buffer(id);
            apply_cursor_position(editor, id, params.line, params.col);
            if !params.focus {
                editor.focus_window(orig_window);
            }
            id
        }
    };

    Ok(EditorOpenResult {
        buffer: BufferRef(buf_id.0),
    })
}

#[cfg(test)]
#[path = "open_tests.rs"]
mod tests;
