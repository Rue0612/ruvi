//! What Ruvi tells language servers it supports (`initialize`).

use lsp_types::{
    ClientCapabilities, ClientCodeActionKindOptions, ClientCodeActionLiteralOptions,
    ClientCodeActionResolveOptions, ClientCompletionItemOptions,
    ClientCompletionItemResolveOptions, ClientInfo, ClientSignatureInformationOptions,
    ClientSignatureParameterInformationOptions, CodeActionClientCapabilities, CodeActionKind,
    CompletionClientCapabilities, DeclarationClientCapabilities, DefinitionClientCapabilities,
    DocumentHighlightClientCapabilities, DocumentSymbolClientCapabilities,
    FileOperationClientCapabilities, GeneralClientCapabilities, HoverClientCapabilities,
    ImplementationClientCapabilities, InitializeParams, InlayHintClientCapabilities, MarkupKind,
    PublishDiagnosticsClientCapabilities, ReferenceClientCapabilities, RenameClientCapabilities,
    SignatureHelpClientCapabilities, TextDocumentClientCapabilities,
    TextDocumentSyncClientCapabilities, TypeDefinitionClientCapabilities, Uri,
    WindowClientCapabilities, WorkspaceClientCapabilities, WorkspaceEditClientCapabilities,
    WorkspaceFolder, WorkspaceFoldersInitializeParams,
};

use std::path::Path;

use serde_json::Value;

use super::{PositionEncoding, name_colors};

/// The same answer for each of the four "go to" capabilities, whose types
/// differ only in name.
macro_rules! goto {
    ($capability:ident) => {
        $capability {
            dynamic_registration: Some(false),
            link_support: Some(false),
        }
    };
}

/// What Ruvi tells servers it supports. Grows as features land (T4.2a/b).
#[must_use]
pub fn client_capabilities() -> ClientCapabilities {
    ClientCapabilities {
        general: Some(GeneralClientCapabilities {
            position_encodings: Some(PositionEncoding::offered()),
            ..GeneralClientCapabilities::default()
        }),
        text_document: Some(TextDocumentClientCapabilities {
            synchronization: Some(TextDocumentSyncClientCapabilities {
                // Servers may register didSave (and its includeText) later.
                dynamic_registration: Some(true),
                did_save: Some(true),
                ..TextDocumentSyncClientCapabilities::default()
            }),
            hover: Some(HoverClientCapabilities {
                content_format: Some(vec![MarkupKind::Markdown, MarkupKind::PlainText]),
                ..HoverClientCapabilities::default()
            }),
            signature_help: Some(SignatureHelpClientCapabilities {
                dynamic_registration: Some(false),
                signature_information: Some(ClientSignatureInformationOptions {
                    documentation_format: Some(vec![MarkupKind::Markdown, MarkupKind::PlainText]),
                    parameter_information: Some(ClientSignatureParameterInformationOptions {
                        label_offset_support: Some(true),
                    }),
                    active_parameter_support: Some(true),
                    no_active_parameter_support: None,
                }),
                context_support: Some(false),
            }),
            completion: Some(completion()),
            inlay_hint: Some(InlayHintClientCapabilities::default()),
            semantic_tokens: Some(name_colors::capabilities()),
            definition: Some(goto!(DefinitionClientCapabilities)),
            declaration: Some(goto!(DeclarationClientCapabilities)),
            type_definition: Some(goto!(TypeDefinitionClientCapabilities)),
            implementation: Some(goto!(ImplementationClientCapabilities)),
            document_symbol: Some(DocumentSymbolClientCapabilities {
                hierarchical_document_symbol_support: Some(true),
                ..DocumentSymbolClientCapabilities::default()
            }),
            document_highlight: Some(DocumentHighlightClientCapabilities::default()),
            references: Some(ReferenceClientCapabilities::default()),
            rename: Some(RenameClientCapabilities {
                dynamic_registration: Some(false),
                prepare_support: Some(false),
                ..RenameClientCapabilities::default()
            }),
            code_action: Some(CodeActionClientCapabilities {
                dynamic_registration: Some(false),
                is_preferred_support: Some(true),
                disabled_support: Some(true),
                data_support: Some(true),
                resolve_support: Some(ClientCodeActionResolveOptions {
                    properties: vec!["edit".to_owned()],
                }),
                code_action_literal_support: Some(ClientCodeActionLiteralOptions {
                    code_action_kind: ClientCodeActionKindOptions {
                        value_set: vec![
                            CodeActionKind::QuickFix,
                            CodeActionKind::Refactor,
                            CodeActionKind::RefactorExtract,
                            CodeActionKind::RefactorInline,
                            CodeActionKind::RefactorRewrite,
                            CodeActionKind::Source,
                            CodeActionKind::SourceOrganizeImports,
                        ],
                    },
                }),
                ..CodeActionClientCapabilities::default()
            }),
            publish_diagnostics: Some(PublishDiagnosticsClientCapabilities {
                version_support: Some(true),
                ..PublishDiagnosticsClientCapabilities::default()
            }),
            ..TextDocumentClientCapabilities::default()
        }),
        window: Some(WindowClientCapabilities {
            work_done_progress: Some(true),
            ..WindowClientCapabilities::default()
        }),
        workspace: Some(WorkspaceClientCapabilities {
            workspace_folders: Some(true),
            configuration: Some(true),
            // Edits come in answers; `workspace/applyEdit` is not handled.
            apply_edit: Some(false),
            workspace_edit: Some(WorkspaceEditClientCapabilities {
                document_changes: Some(true),
                resource_operations: Some(Vec::new()),
                ..WorkspaceEditClientCapabilities::default()
            }),
            file_operations: Some(FileOperationClientCapabilities {
                dynamic_registration: Some(false),
                will_rename: Some(true),
                ..FileOperationClientCapabilities::default()
            }),
            ..WorkspaceClientCapabilities::default()
        }),
        ..ClientCapabilities::default()
    }
}

/// The `initialize` request for a server of the project at `root`.
pub(super) fn initialize_params(
    root: &Path,
    root_uri: Uri,
    initialization_options: Option<Value>,
) -> InitializeParams {
    let folder_name = root.file_name().map_or_else(
        || root.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    InitializeParams {
        process_id: i32::try_from(std::process::id()).ok(),
        initialization_options,
        capabilities: client_capabilities(),
        workspace_folders_initialize_params: WorkspaceFoldersInitializeParams {
            workspace_folders: Some(
                vec![WorkspaceFolder {
                    uri: root_uri,
                    name: folder_name,
                }]
                .into(),
            ),
        },
        client_info: Some(ClientInfo {
            name: "ruvi".into(),
            version: Some(crate::protocols_version().into()),
        }),
        ..InitializeParams::default()
    }
}

/// What the completion menu takes.
fn completion() -> CompletionClientCapabilities {
    CompletionClientCapabilities {
        dynamic_registration: Some(false),
        completion_item: Some(ClientCompletionItemOptions {
            snippet_support: Some(true),
            deprecated_support: Some(true),
            label_details_support: Some(true),
            // Without the first, rust-analyzer offers no names to
            // import. The menu shows no documentation, and leaving it
            // out of the list is what makes that server answer for
            // single entries.
            resolve_support: Some(ClientCompletionItemResolveOptions {
                properties: vec!["additionalTextEdits".to_owned(), "documentation".to_owned()],
            }),
            ..ClientCompletionItemOptions::default()
        }),
        context_support: Some(true),
        ..CompletionClientCapabilities::default()
    }
}
