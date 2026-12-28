//! A file of a review that starts from the text of a pull request and not
//! from the user's file (decision 0086). Nothing of it is read from the
//! folder or written there.

use ruvi_core::buffer::Buffer;
use ruvi_core::review::ReviewFile;
use ruvi_protocols::jsonrpc::ResponseError;
use ruvi_protocols::plugin::{ReviewBase, ReviewFileChange};

use super::super::invalid;
use super::super::roots::Root;
use super::{apply_edits_in_memory, resolve_checked_path};

/// The review of `change`, which starts from `base`.
///
/// # Errors
/// When it doesn't come by `path` alone, its path is outside `roots` or one
/// of Git's own, or it deletes a file that isn't there.
pub(super) fn prepare(
    idx: usize,
    change: &ReviewFileChange,
    base: &ReviewBase,
    roots: &[Root],
) -> Result<ReviewFile, ResponseError> {
    let refused = |why: &str| Err(invalid(format!("change {idx}: {why}")));
    let Some(raw) = change.path.as_deref() else {
        return refused("`base` needs a `path`");
    };
    if change.buffer.is_some() || change.version.is_some() {
        return refused("`base` doesn't go with `buffer` or `version`");
    }
    let path = resolve_checked_path(raw, roots)?;
    // As a file is loaded: a review has one kind of line end.
    let text = base.text.as_deref().map(|text| text.replace("\r\n", "\n"));
    if change.delete {
        return match text {
            Some(text) if change.edits.is_empty() => Ok(ReviewFile::deletion_from(path, &text)),
            _ => refused("a deletion has the `text` of its `base`, and no `edits`"),
        };
    }
    let text = text.unwrap_or_default();
    let after = apply_edits_in_memory(idx, &Buffer::from_text(&text), &change.edits)?;
    let mut file = ReviewFile::from_texts(path, None, None, &text, &after);
    file.given_base = true;
    Ok(file)
}
