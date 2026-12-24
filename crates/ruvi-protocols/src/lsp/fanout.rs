//! Concurrent LSP request fan-out with deterministic server order.
//!
//! Two modes are provided using `tokio::task::JoinSet`:
//! - [`collect_ordered`] runs every server concurrently and returns all
//!   outcomes in the original `items` order.
//! - [`first_in_order`] runs every server concurrently and returns the
//!   earliest usable [`Step::Ready`] in original `items` order (or aborts
//!   immediately on [`Step::Abort`]), cancelling unfinished secondary tasks so
//!   their `Connection::request` futures send `$/cancelRequest`.
//!
//! Both modes bypass `JoinSet` when zero or one server is eligible.

use std::future::Future;

use ruvi_core::tx::BufferVersion;
use tokio::task::JoinSet;

use super::LspClient;

/// Outcome of one server task in [`first_in_order`].
pub(crate) enum Step<T, F> {
    /// Usable answer that wins if no earlier server produced one.
    Ready(T),
    /// Non-usable answer (empty, error, timeout); fold and continue to the next server.
    Fallback(F),
    /// The text the request was about is gone; abort remaining servers now.
    Abort(T),
}

#[expect(
    clippy::mismatching_type_param_order,
    reason = "answers and fallbacks share one type here"
)]
impl<T> Step<T, T> {
    /// What a [`RequestError::Stale`](super::RequestError::Stale) from
    /// `client` means. When the text of `uri` moved on, no server's answer is
    /// of use. When it did not, only this server gave up on its own answer
    /// (`ContentModified`), and the others still count.
    pub(crate) fn stale(
        client: &LspClient,
        uri: &lsp_types::Uri,
        version: BufferVersion,
        outcome: T,
    ) -> Self {
        if client.is_current(uri, version) {
            Self::Fallback(outcome)
        } else {
            Self::Abort(outcome)
        }
    }
}

/// Runs `make_fut` for every item concurrently and returns all results in input order.
pub(crate) async fn collect_ordered<I, Fut, T>(
    items: Vec<I>,
    mut make_fut: impl FnMut(I) -> Fut,
) -> Vec<T>
where
    Fut: Future<Output = T> + Send + 'static,
    T: Send + 'static,
{
    let len = items.len();
    if len == 0 {
        return Vec::new();
    }
    if len == 1 {
        let Some(item) = items.into_iter().next() else {
            return Vec::new();
        };
        return vec![make_fut(item).await];
    }

    let mut set = JoinSet::new();
    for (idx, item) in items.into_iter().enumerate() {
        let fut = make_fut(item);
        set.spawn(async move { (idx, fut.await) });
    }

    let mut slots: Vec<Option<T>> = (0..len).map(|_| None).collect();
    while let Some(joined) = set.join_next().await {
        if let Ok((idx, value)) = joined {
            slots[idx] = Some(value);
        }
    }
    slots.into_iter().flatten().collect()
}

/// Runs `make_fut` for every item concurrently and resolves in original priority order.
///
/// As soon as the earliest unresolved server produces [`Step::Ready`] (with all
/// preceding servers having produced [`Step::Fallback`]), or any server produces
/// [`Step::Abort`], all remaining tasks are aborted and shut down so dropped
/// request futures emit `$/cancelRequest`.
pub(crate) async fn first_in_order<I, Fut, T, F, Fold>(
    items: Vec<I>,
    mut make_fut: impl FnMut(I) -> Fut,
    default: T,
    mut fold_fallback: Fold,
) -> T
where
    Fut: Future<Output = Step<T, F>> + Send + 'static,
    T: Send + 'static,
    F: Send + 'static,
    Fold: FnMut(T, F) -> T,
{
    let len = items.len();
    if len == 0 {
        return default;
    }
    if len == 1 {
        let Some(item) = items.into_iter().next() else {
            return default;
        };
        return match make_fut(item).await {
            Step::Ready(val) | Step::Abort(val) => val,
            Step::Fallback(fb) => fold_fallback(default, fb),
        };
    }

    let mut set = JoinSet::new();
    for (idx, item) in items.into_iter().enumerate() {
        let fut = make_fut(item);
        set.spawn(async move { (idx, fut.await) });
    }

    let mut pending: Vec<Option<Step<T, F>>> = (0..len).map(|_| None).collect();
    let mut next = 0usize;
    let mut acc = default;

    while let Some(joined) = set.join_next().await {
        let Ok((idx, step)) = joined else {
            continue;
        };
        if let Step::Abort(val) = step {
            set.shutdown().await;
            return val;
        }
        pending[idx] = Some(step);
        while next < len {
            let Some(slot) = pending[next].take() else {
                break;
            };
            next += 1;
            match slot {
                Step::Ready(val) | Step::Abort(val) => {
                    set.shutdown().await;
                    return val;
                }
                Step::Fallback(fb) => {
                    acc = fold_fallback(acc, fb);
                }
            }
        }
    }

    // Drain any resolved slots after a panicked task (defensive).
    for slot in pending.into_iter().skip(next).flatten() {
        match slot {
            Step::Ready(val) | Step::Abort(val) => return val,
            Step::Fallback(fb) => acc = fold_fallback(acc, fb),
        }
    }
    acc
}
