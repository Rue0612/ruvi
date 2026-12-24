use lsp_types::{
    AnnotatedTextEdit, CreateFile, DocumentChangeOperation, DocumentChanges, OneOf,
    OptionalVersionedTextDocumentIdentifier, ResourceOp, TextDocumentEdit,
};

use super::*;

fn uri(path: &str) -> lsp_types::Uri {
    path_to_uri(std::path::Path::new(path)).unwrap()
}

fn versioned(path: &str) -> OptionalVersionedTextDocumentIdentifier {
    OptionalVersionedTextDocumentIdentifier {
        uri: uri(path),
        version: None,
    }
}

fn at(line: u32, start: u32, end: u32, text: &str) -> TextEdit {
    TextEdit::new(
        Range::new(Position::new(line, start), Position::new(line, end)),
        text.to_owned(),
    )
}

#[test]
fn plain_changes_are_grouped_per_file_with_the_open_versions() {
    let edit = WorkspaceEdit {
        changes: Some(HashMap::from([
            (uri("/w/a.rs"), vec![at(0, 0, 1, "x")]),
            (uri("/w/b.rs"), vec![at(2, 0, 1, "x"), at(3, 0, 1, "x")]),
        ])),
        ..WorkspaceEdit::default()
    };
    let open = HashMap::from([(PathBuf::from("/w/a.rs"), BufferVersion(7))]);
    let plan = plan_of(edit, PositionEncoding::Utf8, &open).unwrap();
    let paths: Vec<_> = plan.files.iter().map(|f| f.path.clone()).collect();
    assert_eq!(paths, [PathBuf::from("/w/a.rs"), PathBuf::from("/w/b.rs")]);
    assert_eq!(plan.files[1].edits.len(), 2);
    assert_eq!(
        plan.versions,
        BTreeMap::from([(PathBuf::from("/w/a.rs"), BufferVersion(7))])
    );
}

#[test]
fn document_changes_keep_annotated_edits_and_merge_repeats() {
    let doc = |edits| TextDocumentEdit {
        text_document: versioned("/w/a.rs"),
        edits,
    };
    let edit = WorkspaceEdit {
        document_changes: Some(DocumentChanges::Edits(vec![
            doc(vec![OneOf::Left(at(0, 0, 1, "a"))]),
            doc(vec![OneOf::Right(AnnotatedTextEdit {
                text_edit: at(1, 0, 1, "b"),
                annotation_id: "x".to_owned(),
            })]),
        ])),
        ..WorkspaceEdit::default()
    };
    let plan = plan_of(edit, PositionEncoding::Utf16, &HashMap::new()).unwrap();
    assert_eq!(plan.files.len(), 1);
    assert_eq!(plan.files[0].edits.len(), 2);
    assert_eq!(plan.encoding, PositionEncoding::Utf16);
}

#[test]
fn a_file_operation_refuses_the_whole_edit() {
    let edit = WorkspaceEdit {
        document_changes: Some(DocumentChanges::Operations(vec![
            DocumentChangeOperation::Edit(TextDocumentEdit {
                text_document: versioned("/w/a.rs"),
                edits: vec![OneOf::Left(at(0, 0, 1, "a"))],
            }),
            DocumentChangeOperation::Op(ResourceOp::Create(CreateFile {
                uri: uri("/w/new.rs"),
                options: None,
                annotation_id: None,
            })),
        ])),
        ..WorkspaceEdit::default()
    };
    let err = plan_of(edit, PositionEncoding::Utf8, &HashMap::new()).unwrap_err();
    assert!(err.contains("create, rename or delete"), "{err}");
}

#[test]
fn an_empty_edit_has_no_files() {
    let plan = plan_of(
        WorkspaceEdit::default(),
        PositionEncoding::Utf8,
        &HashMap::new(),
    )
    .unwrap();
    assert_eq!(plan.files, [] as [_; 0]);
}

#[test]
fn diagnostics_touching_the_range_count() {
    let range = |l, s, e| Range::new(Position::new(l, s), Position::new(l, e));
    assert!(touches(range(1, 2, 5), range(1, 5, 5)));
    assert!(touches(range(1, 2, 5), range(1, 0, 3)));
    assert!(!touches(range(1, 2, 5), range(1, 6, 7)));
    assert!(!touches(range(1, 2, 5), range(2, 0, 9)));
}

#[test]
fn disabled_actions_are_skipped_and_titles_read() {
    let action = |disabled: bool| {
        CodeActionOrCommand::CodeAction(CodeAction {
            title: "Extract".to_owned(),
            disabled: disabled.then(|| lsp_types::CodeActionDisabled {
                reason: "no".to_owned(),
            }),
            ..CodeAction::default()
        })
    };
    assert!(!is_disabled(&action(false)));
    assert!(is_disabled(&action(true)));
    assert_eq!(title_of(&action(false)), "Extract");
    let command = CodeActionOrCommand::Command(Command::new("Run".into(), "x".into(), None));
    assert_eq!(title_of(&command), "Run");
}
