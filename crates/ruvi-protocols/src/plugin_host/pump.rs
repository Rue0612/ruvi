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
    method == methods::PACKAGES_RUN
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
                    tracing::debug!(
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
        Some("error") => tracing::error!(target: "ruvi::plugin", "{plugin}: {message}"),
        Some("warn") => tracing::warn!(target: "ruvi::plugin", "{plugin}: {message}"),
        Some("debug" | "trace") => tracing::debug!(target: "ruvi::plugin", "{plugin}: {message}"),
        _ => tracing::info!(target: "ruvi::plugin", "{plugin}: {message}"),
    }
}

/// Checks a plugin → Ruvi request and hands it to the editor thread.
fn route_call(conn: &Arc<Connection>, ctx: &Pump, id: RequestId, method: String, params: Value) {
    let refuse = |code: i64, message: String| {
        let _ = conn.respond(id.clone(), Err(ResponseError::new(code, message)));
    };
    match plugin_method_access(&method) {
        None => refuse(
            error_codes::METHOD_NOT_FOUND,
            format!("unknown method `{method}`"),
        ),
        Some(Access::Needs(capability)) if !ctx.granted.contains(&capability) => refuse(
            PERMISSION_DENIED,
            format!("`{method}` needs the `{capability}` permission"),
        ),
        Some(_) if method == methods::LOG => {
            // `log` is a notification; as a request it is just acknowledged.
            let _ = conn.respond(id, Ok(Value::Null));
        }
        Some(_) => {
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
                let _ = conn.respond(id, result);
            });
        }
    }
}

#[cfg(test)]
mod long_call_tests {
    use super::*;

    #[test]
    fn only_calls_that_wait_for_the_user_get_the_long_timeout() {
        assert!(method_is_long(methods::PACKAGES_RUN));
        for m in [
            methods::PACKAGES_LIST,
            methods::EDITOR_EDIT,
            methods::UI_OPEN,
        ] {
            assert!(!method_is_long(m), "{m}");
        }
    }
}
