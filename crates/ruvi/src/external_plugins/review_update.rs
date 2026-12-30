//! `review/update`: an open review proposed again, because the user's files
//! changed under it (decision 0050).

use ruvi_core::editor::EditorState;
use ruvi_core::review::ReviewFile;
use ruvi_protocols::jsonrpc::ResponseError;
use ruvi_protocols::plugin::{ReviewFileChange, ReviewUpdateParams};

use super::super::invalid;
use super::super::review_list::{check_changes, check_files};
use super::super::roots::Root;
use super::{PluginReviews, prepare_review_file};

impl PluginReviews {
    /// Whether review `id` shows a list of texts.
    pub(crate) fn is_list(&self, id: u64) -> bool {
        let mut sessions = self.store.sessions().iter();
        sessions.any(|s| s.id == id && s.list.is_some())
    }

    /// Serves `review/update`: proposes the review again in its own tab, with
    /// the user's edits and answers kept. A file `params` leaves out stays,
    /// with nothing proposed, so files keep their place.
    ///
    /// # Errors
    /// Those of `review/propose`, and when `plugin` has no such review. The
    /// review is as it was then.
    pub(crate) fn update(
        &mut self,
        plugin: &str,
        params: &ReviewUpdateParams,
        editor: &mut EditorState,
        allowed_roots: &[Root],
    ) -> Result<(), ResponseError> {
        if params.changes.is_empty() {
            return Err(invalid("review/update requires at least one file change"));
        }
        // The user's last edits count too.
        let _ = self.sync(editor);
        let id = params.review.0;
        let session = self
            .store
            .get_mut(id)
            .filter(|s| s.plugin == plugin)
            .ok_or_else(|| invalid(format!("no review {id} owned by plugin `{plugin}`")))?;
        if session.list.is_some() {
            check_changes(&params.changes)?;
        }
        let changes = params.changes.iter().enumerate();
        let mut fresh = changes
            .map(|(i, change)| prepare_review_file(i, change, editor, allowed_roots))
            .collect::<Result<Vec<ReviewFile>, _>>()?;
        if session.list.is_some() {
            check_files(&fresh, editor)?;
        }
        let (mut files, mut same) = (Vec::new(), Vec::new());
        for old in &session.files {
            let again = fresh.iter().position(|f| f.path == old.path);
            let mut file = match again.map(|at| fresh.remove(at)) {
                // An earlier try to finish deleted it.
                _ if old.deletion.is_some_and(|deletion| deletion.done) => old.clone(),
                Some(file) => file,
                None => prepare_review_file(files.len(), &nothing(old), editor, allowed_roots)?,
            };
            same.push(file.take_over(old));
            files.push(file);
        }
        files.append(&mut fresh);
        session.files = files;
        session.revision += 1;
        if params.description.is_some() {
            session.description.clone_from(&params.description);
        }
        if let Some(view) = self.views.get_mut(&id) {
            view.update(editor, session, &same)?;
        }
        let _ = self.sync(editor);
        Ok(())
    }
}

/// The change that proposes nothing for the file of `old`.
fn nothing(old: &ReviewFile) -> ReviewFileChange {
    ReviewFileChange {
        path: Some(old.path.display().to_string()),
        buffer: None,
        version: None,
        edits: Vec::new(),
        delete: false,
    }
}

#[cfg(test)]
#[path = "review_update_tests.rs"]
mod tests;
