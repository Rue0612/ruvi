//! Grouping LSP `WorkspaceEdit` changes into an [`EditPlan`].

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use lsp_types::{DocumentChanges, OneOf, TextEdit, WorkspaceEdit};
use ruvi_core::tx::BufferVersion;

use super::super::PositionEncoding;
use super::super::uri::uri_to_path;
use super::{EditPlan, FileEdits};

/// Groups the text edits of `edit` per file.
///
/// # Errors
/// A message when `edit` creates, renames or deletes files, or names a file
/// that is not a local path.
pub fn plan_of<S: ::std::hash::BuildHasher>(
    edit: WorkspaceEdit,
    encoding: PositionEncoding,
    open_versions: &HashMap<PathBuf, BufferVersion, S>,
) -> Result<EditPlan, String> {
    let mut per_file: BTreeMap<PathBuf, Vec<TextEdit>> = BTreeMap::new();
    let mut add = |uri: &lsp_types::Uri, edits: Vec<TextEdit>| -> Result<(), String> {
        let path = uri_to_path(uri).ok_or_else(|| format!("not a local file: {}", uri.as_str()))?;
        let path = std::path::absolute(&path).unwrap_or(path);
        per_file.entry(path).or_default().extend(edits);
        Ok(())
    };
    if let Some(changes) = edit.changes {
        for (uri, edits) in changes {
            add(&uri, edits)?;
        }
    }
    match edit.document_changes {
        None => {}
        Some(DocumentChanges::Edits(documents)) => {
            for document in documents {
                add(&document.text_document.uri, plain_edits(document.edits))?;
            }
        }
        Some(DocumentChanges::Operations(operations)) => {
            for operation in operations {
                match operation {
                    lsp_types::DocumentChangeOperation::Edit(document) => {
                        add(&document.text_document.uri, plain_edits(document.edits))?;
                    }
                    lsp_types::DocumentChangeOperation::Op(_) => {
                        return Err(
                            "the server wants to create, rename or delete files, which Ruvi does not do yet"
                                .to_owned(),
                        );
                    }
                }
            }
        }
    }
    let files: Vec<FileEdits> = per_file
        .into_iter()
        .filter(|(_, edits)| !edits.is_empty())
        .map(|(path, edits)| FileEdits { path, edits })
        .collect();
    let versions = files
        .iter()
        .filter_map(|f| open_versions.get(&f.path).map(|v| (f.path.clone(), *v)))
        .collect();
    Ok(EditPlan {
        files,
        encoding,
        versions,
    })
}

fn plain_edits(edits: Vec<OneOf<TextEdit, lsp_types::AnnotatedTextEdit>>) -> Vec<TextEdit> {
    edits
        .into_iter()
        .map(|e| match e {
            OneOf::Left(edit) => edit,
            OneOf::Right(annotated) => annotated.text_edit,
        })
        .collect()
}
