//! Asks a file's servers for a rename, code actions or formatting.

use std::sync::Arc;

use super::*;

pub(super) async fn ask(
    clients: &[Arc<LspClient>],
    request: &Arc<RefactorRequest>,
) -> RefactorOutcome {
    let Some(path) = std::path::absolute(&request.path).ok() else {
        return RefactorOutcome::Unsupported;
    };
    let Some(uri) = path_to_uri(&path) else {
        return RefactorOutcome::Unsupported;
    };
    match &request.op {
        RefactorOp::RunAction(item) => {
            let Some(client) = clients.iter().find(|c| c.name() == item.server) else {
                return RefactorOutcome::Failed(format!("{} is not running", item.server));
            };
            bounded(
                client,
                &uri,
                request,
                run_action(client, &uri, request, item),
            )
            .await
        }
        RefactorOp::ListActions { end } => list_all_actions(clients, &uri, request, *end).await,
        RefactorOp::Rename(name) => {
            let eligible: Vec<_> = clients
                .iter()
                .filter(|c| supports_rename(c))
                .cloned()
                .collect();
            fanout::first_in_order(
                eligible,
                |client| {
                    let uri = uri.clone();
                    let request = Arc::clone(request);
                    let name = name.clone();
                    async move {
                        bounded_step(
                            &client,
                            &uri,
                            &request,
                            rename(&client, &uri, &request, &name),
                        )
                        .await
                    }
                },
                RefactorOutcome::Unsupported,
                fold_fallback,
            )
            .await
        }
        RefactorOp::Format(settings) => {
            let settings = *settings;
            let path = Arc::new(path);
            let eligible: Vec<_> = clients
                .iter()
                .filter(|c| format::supports(c))
                .cloned()
                .collect();
            fanout::first_in_order(
                eligible,
                |client| {
                    let uri = uri.clone();
                    let path = Arc::clone(&path);
                    let request = Arc::clone(request);
                    async move {
                        format::run_one(&client, &uri, &path, &request, settings)
                            .await
                            .unwrap_or(Step::Fallback(RefactorOutcome::Unsupported))
                    }
                },
                RefactorOutcome::Unsupported,
                fold_fallback,
            )
            .await
        }
    }
}

/// The code actions of every server, in the servers' order.
async fn list_all_actions(
    clients: &[Arc<LspClient>],
    uri: &lsp_types::Uri,
    request: &Arc<RefactorRequest>,
    end: usize,
) -> RefactorOutcome {
    let eligible: Vec<_> = clients
        .iter()
        .filter(|c| supports_actions(c))
        .cloned()
        .collect();
    let outcomes = fanout::collect_ordered(eligible, |client| {
        let uri = uri.clone();
        let request = Arc::clone(request);
        async move {
            bounded(
                &client,
                &uri,
                &request,
                list_actions(&client, &uri, &request, end),
            )
            .await
        }
    })
    .await;
    let mut outcome = RefactorOutcome::Unsupported;
    let mut actions = Vec::new();
    for step in outcomes {
        match step {
            RefactorOutcome::Actions(found) => actions.extend(found),
            other => outcome = fold_fallback(outcome, other),
        }
    }
    if actions.is_empty() {
        return outcome;
    }
    actions.truncate(MAX_ACTIONS);
    RefactorOutcome::Actions(actions)
}

/// The outcome to tell when no server had edits: the first failure, unless one
/// answered that there is nothing.
pub(in crate::lsp) fn fold_fallback(
    acc: RefactorOutcome,
    step: RefactorOutcome,
) -> RefactorOutcome {
    match step {
        RefactorOutcome::Nothing => RefactorOutcome::Nothing,
        RefactorOutcome::Failed(why) if matches!(acc, RefactorOutcome::Unsupported) => {
            RefactorOutcome::Failed(why)
        }
        _ => acc,
    }
}

/// Waits for `work` at most [`REQUEST_TIMEOUT`].
async fn bounded<F>(
    client: &LspClient,
    uri: &lsp_types::Uri,
    request: &RefactorRequest,
    work: F,
) -> RefactorOutcome
where
    F: std::future::Future<Output = Result<RefactorOutcome, RequestError>>,
{
    match bounded_step(client, uri, request, work).await {
        Step::Ready(out) | Step::Fallback(out) | Step::Abort(out) => out,
    }
}

async fn bounded_step<F>(
    client: &LspClient,
    uri: &lsp_types::Uri,
    request: &RefactorRequest,
    work: F,
) -> Step<RefactorOutcome, RefactorOutcome>
where
    F: std::future::Future<Output = Result<RefactorOutcome, RequestError>>,
{
    match tokio::time::timeout(REQUEST_TIMEOUT, work).await {
        Ok(Ok(RefactorOutcome::Nothing)) => Step::Fallback(RefactorOutcome::Nothing),
        Ok(Ok(RefactorOutcome::Failed(why))) => Step::Fallback(RefactorOutcome::Failed(why)),
        Ok(Ok(found)) => Step::Ready(found),
        Ok(Err(RequestError::Stale)) => {
            Step::stale(client, uri, request.version, RefactorOutcome::Nothing)
        }
        Ok(Err(err)) => {
            Step::Fallback(RefactorOutcome::Failed(format!("{}: {err}", client.name())))
        }
        Err(_) => Step::Fallback(RefactorOutcome::Failed(format!(
            "{} timed out",
            client.name()
        ))),
    }
}
