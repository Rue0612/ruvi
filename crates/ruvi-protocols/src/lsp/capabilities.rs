//! What a server can do: its static `initialize` capabilities plus the
//! ones it registers and unregisters at run time.
//!
//! Servers may announce features after `initialize` with
//! `client/registerCapability` (and withdraw them with
//! `client/unregisterCapability`) for the capabilities where the client
//! advertised `dynamicRegistration`. [`Registrations`] keeps the live set,
//! keyed by registration id, so a feature is on when either source says so.
//!
//! Registrations are kept per method, not per document: a registration's
//! `documentSelector` is stored but not matched yet, so a feature counts as
//! on for every document of that server.

use std::collections::HashMap;

use lsp_types::{
    Registration, RegistrationParams, ServerCapabilities, TextDocumentSaveRegistrationOptions,
    TextDocumentSyncCapability, TextDocumentSyncKind, TextDocumentSyncSaveOptions,
    UnregistrationParams,
};
use serde_json::Value;

use crate::jsonrpc::{ResponseError, error_codes};

/// The `textDocument/didSave` method.
pub const DID_SAVE: &str = "textDocument/didSave";

/// The capabilities a server registered at run time, by registration id.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Registrations {
    by_id: HashMap<String, Registration>,
}

impl Registrations {
    /// Applies `client/registerCapability`. A registration with an id that is
    /// already live replaces it.
    pub fn register(&mut self, params: RegistrationParams) {
        for registration in params.registrations {
            self.by_id.insert(registration.id.clone(), registration);
        }
    }

    /// Applies `client/unregisterCapability`. Unknown ids are ignored.
    pub fn unregister(&mut self, params: &UnregistrationParams) {
        for unregistration in &params.unregisterations {
            self.by_id.remove(&unregistration.id);
        }
    }

    /// The live registrations for `method`.
    pub fn for_method<'a>(&'a self, method: &'a str) -> impl Iterator<Item = &'a Registration> {
        self.by_id.values().filter(move |r| r.method == method)
    }

    /// Whether the server registered `method`.
    #[must_use]
    pub fn has(&self, method: &str) -> bool {
        self.for_method(method).next().is_some()
    }

    /// Answers a `client/registerCapability` or `client/unregisterCapability`
    /// request, applying it first. Returns `None` for any other method.
    ///
    /// Malformed parameters are answered with `InvalidParams` and change
    /// nothing.
    pub fn handle_request(
        &mut self,
        method: &str,
        params: Option<&Value>,
    ) -> Option<Result<Value, ResponseError>> {
        let parsed = match method {
            "client/registerCapability" => parse(params).map(|p| self.register(p)),
            "client/unregisterCapability" => parse(params).map(|p| self.unregister(&p)),
            _ => return None,
        };
        Some(parsed.map(|()| Value::Null))
    }
}

fn parse<T: serde::de::DeserializeOwned>(params: Option<&Value>) -> Result<T, ResponseError> {
    let value = params.cloned().unwrap_or(Value::Null);
    serde_json::from_value(value)
        .map_err(|err| ResponseError::new(error_codes::INVALID_PARAMS, err.to_string()))
}

/// How much of a changed document the server wants in `didChange`.
///
/// A server that does not state a sync kind gets none (the LSP default).
#[must_use]
pub fn change_kind(server: &ServerCapabilities) -> TextDocumentSyncKind {
    match &server.text_document_sync {
        Some(TextDocumentSyncCapability::Kind(kind)) => *kind,
        Some(TextDocumentSyncCapability::Options(options)) => {
            options.change.unwrap_or(TextDocumentSyncKind::NONE)
        }
        None => TextDocumentSyncKind::NONE,
    }
}

/// How the server wants `textDocument/didSave`, if at all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SavePolicy {
    /// Send the document's text with the notification.
    pub include_text: bool,
}

/// Whether to send `didSave`, from the static `textDocumentSync.save`
/// option or a dynamic registration (the text is included if either asks
/// for it).
#[must_use]
pub fn save_policy(server: &ServerCapabilities, dynamic: &Registrations) -> Option<SavePolicy> {
    let static_save = match &server.text_document_sync {
        Some(TextDocumentSyncCapability::Options(options)) => match &options.save {
            Some(TextDocumentSyncSaveOptions::Supported(true)) => Some(false),
            Some(TextDocumentSyncSaveOptions::SaveOptions(save)) => {
                Some(save.include_text.unwrap_or(false))
            }
            Some(TextDocumentSyncSaveOptions::Supported(false)) | None => None,
        },
        // A bare sync kind says nothing about saves.
        Some(TextDocumentSyncCapability::Kind(_)) | None => None,
    };
    let dynamic_save = dynamic
        .for_method(DID_SAVE)
        .map(|r| {
            r.register_options
                .clone()
                .and_then(|o| serde_json::from_value::<TextDocumentSaveRegistrationOptions>(o).ok())
                .and_then(|o| o.include_text)
                .unwrap_or(false)
        })
        .reduce(|a, b| a || b);
    match (static_save, dynamic_save) {
        (None, None) => None,
        (a, b) => Some(SavePolicy {
            include_text: a.unwrap_or(false) || b.unwrap_or(false),
        }),
    }
}

#[cfg(test)]
mod tests {
    use lsp_types::{SaveOptions, TextDocumentSyncKind, TextDocumentSyncOptions};
    use serde_json::json;

    use super::*;

    fn with_save(save: Option<TextDocumentSyncSaveOptions>) -> ServerCapabilities {
        ServerCapabilities {
            text_document_sync: Some(TextDocumentSyncCapability::Options(
                TextDocumentSyncOptions {
                    save,
                    ..TextDocumentSyncOptions::default()
                },
            )),
            ..ServerCapabilities::default()
        }
    }

    fn register(regs: &mut Registrations, id: &str, method: &str, options: &Value) {
        let params =
            json!({"registrations": [{"id": id, "method": method, "registerOptions": options}]});
        assert_eq!(
            regs.handle_request("client/registerCapability", Some(&params)),
            Some(Ok(Value::Null))
        );
    }

    #[test]
    fn registrations_are_added_replaced_and_removed_by_id() {
        let mut regs = Registrations::default();
        register(
            &mut regs,
            "1",
            "workspace/didChangeWatchedFiles",
            &json!({"watchers": []}),
        );
        register(&mut regs, "2", DID_SAVE, &json!({}));
        assert!(regs.has(DID_SAVE));
        // The same id again replaces the registration.
        register(&mut regs, "2", "textDocument/formatting", &json!({}));
        assert!(!regs.has(DID_SAVE));
        assert!(regs.has("textDocument/formatting"));

        let params = json!({"unregisterations": [{"id": "1", "method": "workspace/didChangeWatchedFiles"}, {"id": "nope", "method": "x"}]});
        assert_eq!(
            regs.handle_request("client/unregisterCapability", Some(&params)),
            Some(Ok(Value::Null))
        );
        assert!(!regs.has("workspace/didChangeWatchedFiles"));
        assert!(regs.has("textDocument/formatting"));
    }

    #[test]
    fn malformed_and_unrelated_requests() {
        let mut regs = Registrations::default();
        let answer = regs.handle_request("client/registerCapability", Some(&json!({"oops": 1})));
        assert!(matches!(answer, Some(Err(e)) if e.code == error_codes::INVALID_PARAMS));
        assert_eq!(regs, Registrations::default());
        assert_eq!(regs.handle_request("workspace/applyEdit", None), None);
    }

    #[test]
    fn change_kind_reads_bare_kind_and_options() {
        let bare = ServerCapabilities {
            text_document_sync: Some(TextDocumentSyncCapability::Kind(TextDocumentSyncKind::FULL)),
            ..ServerCapabilities::default()
        };
        assert_eq!(change_kind(&bare), TextDocumentSyncKind::FULL);
        let options = ServerCapabilities {
            text_document_sync: Some(TextDocumentSyncCapability::Options(
                TextDocumentSyncOptions {
                    change: Some(TextDocumentSyncKind::INCREMENTAL),
                    ..TextDocumentSyncOptions::default()
                },
            )),
            ..ServerCapabilities::default()
        };
        assert_eq!(change_kind(&options), TextDocumentSyncKind::INCREMENTAL);
        assert_eq!(
            change_kind(&ServerCapabilities::default()),
            TextDocumentSyncKind::NONE
        );
    }

    #[test]
    fn save_policy_comes_from_static_options_or_registrations() {
        let none = Registrations::default();
        assert_eq!(save_policy(&ServerCapabilities::default(), &none), None);
        let kind_only = ServerCapabilities {
            text_document_sync: Some(TextDocumentSyncCapability::Kind(
                TextDocumentSyncKind::INCREMENTAL,
            )),
            ..ServerCapabilities::default()
        };
        assert_eq!(save_policy(&kind_only, &none), None);
        assert_eq!(save_policy(&with_save(Some(false.into())), &none), None);
        assert_eq!(
            save_policy(&with_save(Some(true.into())), &none),
            Some(SavePolicy {
                include_text: false
            })
        );
        let with_text = SaveOptions {
            include_text: Some(true),
        };
        assert_eq!(
            save_policy(&with_save(Some(with_text.into())), &none),
            Some(SavePolicy { include_text: true })
        );

        let mut dynamic = Registrations::default();
        register(
            &mut dynamic,
            "s",
            DID_SAVE,
            &json!({"includeText": true, "documentSelector": null}),
        );
        assert_eq!(
            save_policy(&kind_only, &dynamic),
            Some(SavePolicy { include_text: true })
        );
    }
}
