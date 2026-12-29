//! Pumps incoming requests and notifications from one running plugin process.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use tokio::sync::{mpsc as async_mpsc, oneshot};

use super::actor::Msg;
use super::supervisor::{HostCall, HostEvent, Out};
use crate::jsonrpc::{RequestId, ResponseError, error_codes};
use crate::lsp::connection::{Connection, Incoming};
use crate::lsp::mailbox::IncomingReceiver;
use crate::plugin::{Access, Capability, PERMISSION_DENIED, methods, plugin_method_access};

pub(super) struct Pump {
    pub(super) name: String,
    pub(super) granted: Arc<BTreeSet<Capability>>,
    pub(super) request_timeout: Duration,
    pub(super) long_request_timeout: Duration,
    pub(super) generation: u64,
    pub(super) inbox: async_mpsc::UnboundedSender<Msg>,
    pub(super) out: Out,
}

/// Calls that answer when a job ends or the user decided, not at once.
fn method_is_long(method: &str) -> bool {
    matches!(
        method,
        methods::PACKAGES_RUN | methods::UI_CONFIRM | methods::BROWSER_OPEN
    )
}

pub(super) async fn pump(mut incoming: IncomingReceiver, conn: Arc<Connection>, ctx: Pump) {
    while let Some(message) = incoming.recv().await {
        match message {
            Incoming::Request(req) => {
                let params = req.params.unwrap_or(Value::Null);
                route_call(&conn, &ctx, req.id, req.method, params);
            }
            Incoming::Notification(note) => {
                if note.method == methods::LOG {
                    log_line(&ctx.name, note.params.as_ref());
                } else {
                    log::debug!(
                        target: "ruvi::plugin",
                        "{}: ignoring notification `{}`",
                        ctx.name,
                        note.method
                    );
                }
            }
        }
    }
    let _ = ctx.inbox.send(Msg::Ended {
        generation: ctx.generation,
    });
}

fn log_line(plugin: &str, params: Option<&Value>) {
    let field = |name: &str| params.and_then(|p| p.get(name)).and_then(Value::as_str);
    let message = field("message").unwrap_or_default();
    // Plugin text, so show control characters escaped.
    let message = message.escape_debug();
    match field("level") {
        Some("error") => log::error!(target: "ruvi::plugin", "{plugin}: {message}"),
        Some("warn") => log::warn!(target: "ruvi::plugin", "{plugin}: {message}"),
        Some("debug" | "trace") => log::debug!(target: "ruvi::plugin", "{plugin}: {message}"),
        _ => log::info!(target: "ruvi::plugin", "{plugin}: {message}"),
    }
}

fn missing_capabilities_error(
    method: &str,
    capabilities: &[Capability],
    granted: &BTreeSet<Capability>,
) -> Option<String> {
    let missing: Vec<&str> = capabilities
        .iter()
        .filter(|cap| !granted.contains(cap))
        .map(|cap| cap.name())
        .collect();
    if missing.is_empty() {
        return None;
    }
    if missing.len() == 1 {
        Some(format!("`{method}` needs the `{}` permission", missing[0]))
    } else {
        let list = missing
            .iter()
            .map(|c| format!("`{c}`"))
            .collect::<Vec<_>>()
            .join(" and ");
        Some(format!("`{method}` needs the {list} permissions"))
    }
}

/// Checks a plugin → Ruvi request and hands it to the editor thread.
fn route_call(conn: &Arc<Connection>, ctx: &Pump, id: RequestId, method: String, params: Value) {
    let refuse = |id: &RequestId, code: i64, message: String| {
        let _ = conn.respond(id, Err(&ResponseError::new(code, message)));
    };
    match plugin_method_access(&method) {
        None => refuse(
            &id,
            error_codes::METHOD_NOT_FOUND,
            format!("unknown method `{method}`"),
        ),
        Some(Access::Needs(capabilities)) => {
            if let Some(message) = missing_capabilities_error(&method, capabilities, &ctx.granted) {
                refuse(&id, PERMISSION_DENIED, message);
                return;
            }
            dispatch_call(conn, ctx, id, method, params);
        }
        Some(Access::Scoped { all, owned }) => {
            let full = missing_capabilities_error(&method, all, &ctx.granted);
            if let Some(message) = full
                && missing_capabilities_error(&method, owned, &ctx.granted).is_some()
            {
                refuse(
                    &id,
                    PERMISSION_DENIED,
                    format!("{message}, or `ui` for a transcript buffer the plugin owns"),
                );
                return;
            }
            dispatch_call(conn, ctx, id, method, params);
        }
        Some(Access::Open) if method == methods::LOG => {
            // `log` is a notification; as a request it is just acknowledged.
            let _ = conn.respond(&id, Ok(&Value::Null));
        }
        // The host finds out itself whether the plugin has a service, and
        // tells the user what is missing.
        Some(Access::Service | Access::Open) => dispatch_call(conn, ctx, id, method, params),
    }
}

fn dispatch_call(conn: &Arc<Connection>, ctx: &Pump, id: RequestId, method: String, params: Value) {
    let (reply, answer) = oneshot::channel();
    let timeout = if method_is_long(&method) {
        ctx.long_request_timeout
    } else {
        ctx.request_timeout
    };
    ctx.out.send(HostEvent::Call(HostCall::new(
        ctx.name.clone(),
        Arc::clone(&ctx.granted),
        method,
        params,
        reply,
    )));
    let conn = Arc::clone(conn);
    tokio::spawn(async move {
        let result = match tokio::time::timeout(timeout, answer).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err(ResponseError::new(
                error_codes::INTERNAL_ERROR,
                "Ruvi dropped the call",
            )),
            Err(_) => Err(ResponseError::new(
                error_codes::INTERNAL_ERROR,
                "Ruvi did not answer in time",
            )),
        };
        let _ = conn.respond(&id, result.as_ref());
    });
}

#[cfg(test)]
mod long_call_tests {
    use super::*;

    #[test]
    fn only_calls_that_wait_for_the_user_get_the_long_timeout() {
        assert!(method_is_long(methods::PACKAGES_RUN));
        assert!(method_is_long(methods::UI_CONFIRM));
        assert!(method_is_long(methods::BROWSER_OPEN));
        for m in [
            methods::PACKAGES_LIST,
            methods::EDITOR_EDIT,
            methods::UI_OPEN,
            methods::REVIEW_PROPOSE,
        ] {
            assert!(!method_is_long(m), "{m}");
        }
    }

    #[test]
    fn multi_capability_check_requires_every_capability() {
        let req = &[Capability::Ui, Capability::ProjectRead];
        let none = BTreeSet::new();
        let err = missing_capabilities_error(methods::EDITOR_OPEN, req, &none).unwrap();
        assert!(
            err.contains("`ui`") && err.contains("`project-read`"),
            "{err}"
        );

        let ui_only = BTreeSet::from([Capability::Ui]);
        let err = missing_capabilities_error(methods::EDITOR_OPEN, req, &ui_only).unwrap();
        assert!(
            err.contains("`project-read`") && !err.contains("`ui`"),
            "{err}"
        );

        let both = BTreeSet::from([Capability::Ui, Capability::ProjectRead]);
        assert_eq!(
            missing_capabilities_error(methods::EDITOR_OPEN, req, &both),
            None
        );
    }
}
