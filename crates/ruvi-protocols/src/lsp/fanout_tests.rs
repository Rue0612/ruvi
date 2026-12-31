//! Multi-server LSP fan-out concurrency, ordering, cancellation, and fallback tests.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use ropey::Rope;
use ruvi_core::tx::BufferVersion;
use serde_json::{Value, json};
use tokio::sync::Notify;

use super::client::{ClientOptions, LspClient};
use super::complete::{self, CompletionOutcome, CompletionRequest};
use super::format::FormatSettings;
use super::library_files::LibraryFiles;
use super::navigate::{self, NavKind, NavOutcome, NavRequest};
use super::refactor::{self, RefactorOp, RefactorOutcome, RefactorRequest};
use super::uri::path_to_uri;
use crate::codec::{FrameReader, FrameWriter};
use crate::jsonrpc::{Message, RequestId, ResponseError};

enum ScriptReply {
    Result(Value),
    Error(i64, String),
}

struct FakeServer {
    client: Arc<LspClient>,
    cancelled: Arc<AtomicBool>,
    cancel_notify: Arc<Notify>,
}

fn test_path() -> PathBuf {
    PathBuf::from(if cfg!(windows) {
        r"C:\work\proj\src\main.rs"
    } else {
        "/work/proj/src/main.rs"
    })
}

fn test_root() -> PathBuf {
    PathBuf::from(if cfg!(windows) {
        r"C:\work\proj"
    } else {
        "/work/proj"
    })
}

async fn fake_server(
    name: &'static str,
    caps: Value,
    delay_ms: u64,
    reply: ScriptReply,
    version: BufferVersion,
) -> FakeServer {
    let (client_end, server_end) = tokio::io::duplex(8192);
    let (client_read, client_write) = tokio::io::split(client_end);
    let (server_read, server_write) = tokio::io::split(server_end);
    let mut reader = FrameReader::new(server_read);
    let mut writer = FrameWriter::new(server_write);

    let cancelled = Arc::new(AtomicBool::new(false));
    let cancel_notify = Arc::new(Notify::new());
    let cancelled_bg = Arc::clone(&cancelled);
    let notify_bg = Arc::clone(&cancel_notify);

    let server_task = tokio::spawn(async move {
        let init_frame = reader.read_frame().await.unwrap().unwrap();
        let Message::Request(init_req) = Message::from_slice(&init_frame).unwrap() else {
            panic!("expected initialize request");
        };
        let init_resp = Message::response_ok(
            init_req.id,
            json!({"capabilities": caps, "serverInfo": {"name": "fake", "version": "1"}}),
        );
        writer.write_frame(&init_resp.to_vec()).await.unwrap();

        let req_id: RequestId = loop {
            let Some(frame) = reader.read_frame().await.unwrap() else {
                return;
            };
            match Message::from_slice(&frame).unwrap() {
                Message::Notification(n) if n.method == "$/cancelRequest" => {
                    cancelled_bg.store(true, Ordering::SeqCst);
                    notify_bg.notify_waiters();
                }
                Message::Request(req) => break req.id,
                _ => {}
            }
        };

        let sleep = tokio::time::sleep(Duration::from_millis(delay_ms));
        tokio::pin!(sleep);
        loop {
            tokio::select! {
                () = &mut sleep => break,
                frame = reader.read_frame() => match frame {
                    Ok(Some(bytes)) => {
                        if let Ok(Message::Notification(n)) = Message::from_slice(&bytes)
                            && n.method == "$/cancelRequest"
                        {
                            cancelled_bg.store(true, Ordering::SeqCst);
                            notify_bg.notify_waiters();
                            return;
                        }
                    }
                    _ => return,
                }
            }
        }

        let response = match reply {
            ScriptReply::Result(value) => Message::response_ok(req_id, value),
            ScriptReply::Error(code, msg) => {
                Message::response_err(Some(req_id), ResponseError::new(code, msg))
            }
        };
        let _ = writer.write_frame(&response.to_vec()).await;

        while let Ok(Some(bytes)) = reader.read_frame().await {
            if let Ok(Message::Notification(n)) = Message::from_slice(&bytes)
                && n.method == "$/cancelRequest"
            {
                cancelled_bg.store(true, Ordering::SeqCst);
                notify_bg.notify_waiters();
                break;
            }
        }
    });

    let options = ClientOptions {
        server_name: name.into(),
        root: test_root(),
        initialization_options: None,
    };
    let (client, _incoming) = LspClient::initialize(client_read, client_write, options)
        .await
        .unwrap();
    let uri = path_to_uri(&test_path()).unwrap();
    client
        .did_open(uri, "rust", version, "fn main() {}\n".into())
        .unwrap();
    drop(server_task);

    FakeServer {
        client: Arc::new(client),
        cancelled,
        cancel_notify,
    }
}

async fn fake_ok(name: &'static str, caps: Value, delay_ms: u64, val: Value) -> FakeServer {
    fake_server(
        name,
        caps,
        delay_ms,
        ScriptReply::Result(val),
        BufferVersion(1),
    )
    .await
}

async fn wait_cancelled(server: &FakeServer) {
    if server.cancelled.load(Ordering::SeqCst) {
        return;
    }
    let _ = tokio::time::timeout(Duration::from_secs(1), server.cancel_notify.notified()).await;
    assert!(
        server.cancelled.load(Ordering::SeqCst),
        "expected $/cancelRequest to be sent to secondary server"
    );
}

fn nav_req(kind: NavKind) -> NavRequest {
    NavRequest {
        id: 1,
        kind,
        path: test_path(),
        version: BufferVersion(1),
        text: Rope::from_str("fn main() {}\n"),
        byte: 3,
    }
}

fn cmp_req() -> CompletionRequest {
    CompletionRequest {
        id: 1,
        path: test_path(),
        version: BufferVersion(1),
        text: Rope::from_str("fn main() {}\n"),
        byte: 3,
        trigger: None,
    }
}

fn ref_req(op: RefactorOp) -> RefactorRequest {
    let version = BufferVersion(1);
    RefactorRequest {
        id: 1,
        path: test_path(),
        version,
        text: Rope::from_str("fn main() {}\n"),
        byte: 3,
        op,
        diagnostics: Vec::new(),
        versions: HashMap::from([(test_path(), version)]),
    }
}

#[tokio::test]
async fn list_actions_fans_out_concurrently_and_preserves_server_order() {
    let caps = json!({"positionEncoding": "utf-8", "codeActionProvider": true});
    let s0 = fake_ok(
        "s0",
        caps.clone(),
        150,
        json!([{"title": "a0", "command": "c0"}]),
    )
    .await;
    let s1 = fake_ok("s1", caps, 150, json!([{"title": "a1", "command": "c1"}])).await;

    let start = Instant::now();
    let reply = refactor::run(
        vec![Arc::clone(&s0.client), Arc::clone(&s1.client)],
        ref_req(RefactorOp::ListActions { end: 3 }),
    )
    .await;
    let elapsed = start.elapsed();

    let RefactorOutcome::Actions(items) = reply.outcome else {
        panic!("expected Actions, got {:?}", reply.outcome);
    };
    let titles: Vec<_> = items
        .iter()
        .map(|i| (i.server.as_str(), i.title.as_str()))
        .collect();
    assert_eq!(titles, vec![("s0", "a0"), ("s1", "a1")]);
    assert!(elapsed < Duration::from_millis(250), "took {elapsed:?}");
}

#[tokio::test]
async fn navigate_fallback_fans_out_concurrently() {
    let caps = json!({"positionEncoding": "utf-8", "hoverProvider": true});
    let s0 = fake_ok("s0", caps.clone(), 150, json!(null)).await;
    let s1 = fake_ok("s1", caps, 150, json!({"contents": "hover from s1"})).await;

    let start = Instant::now();
    let reply = navigate::run(
        vec![Arc::clone(&s0.client), Arc::clone(&s1.client)],
        nav_req(NavKind::Hover),
        LibraryFiles::default(),
    )
    .await;
    let elapsed = start.elapsed();

    assert_eq!(reply.outcome, NavOutcome::Hover("hover from s1".into()));
    assert!(elapsed < Duration::from_millis(250), "took {elapsed:?}");
}

#[tokio::test]
async fn complete_fallback_fans_out_concurrently() {
    let caps = json!({"positionEncoding": "utf-8", "completionProvider": {}});
    let s0 = fake_ok("s0", caps.clone(), 150, json!([])).await;
    let s1 = fake_ok("s1", caps, 150, json!([{"label": "from-s1"}])).await;

    let start = Instant::now();
    let reply = complete::run(
        vec![Arc::clone(&s0.client), Arc::clone(&s1.client)],
        cmp_req(),
    )
    .await;
    let elapsed = start.elapsed();

    let CompletionOutcome::Items { entries, .. } = reply.outcome else {
        panic!("expected Items, got {:?}", reply.outcome);
    };
    assert_eq!(entries[0].label, "from-s1");
    assert!(elapsed < Duration::from_millis(250), "took {elapsed:?}");
}

#[tokio::test]
async fn navigate_primary_wins_fast_and_cancels_secondary() {
    let caps = json!({"positionEncoding": "utf-8", "hoverProvider": true});
    let s0 = fake_ok("s0", caps.clone(), 50, json!({"contents": "primary"})).await;
    let s1 = fake_ok("s1", caps, 500, json!({"contents": "secondary"})).await;

    let start = Instant::now();
    let reply = navigate::run(
        vec![Arc::clone(&s0.client), Arc::clone(&s1.client)],
        nav_req(NavKind::Hover),
        LibraryFiles::default(),
    )
    .await;
    let elapsed = start.elapsed();

    assert_eq!(reply.outcome, NavOutcome::Hover("primary".into()));
    assert!(elapsed < Duration::from_millis(150), "took {elapsed:?}");
    wait_cancelled(&s1).await;
}

#[tokio::test]
async fn complete_primary_wins_fast_and_cancels_secondary() {
    let caps = json!({"positionEncoding": "utf-8", "completionProvider": {}});
    let s0 = fake_ok("s0", caps.clone(), 50, json!([{"label": "primary"}])).await;
    let s1 = fake_ok("s1", caps, 500, json!([{"label": "secondary"}])).await;

    let start = Instant::now();
    let reply = complete::run(
        vec![Arc::clone(&s0.client), Arc::clone(&s1.client)],
        cmp_req(),
    )
    .await;
    let elapsed = start.elapsed();

    let CompletionOutcome::Items { entries, .. } = reply.outcome else {
        panic!("expected Items, got {:?}", reply.outcome);
    };
    assert_eq!(entries[0].label, "primary");
    assert!(elapsed < Duration::from_millis(150), "took {elapsed:?}");
    wait_cancelled(&s1).await;
}

#[tokio::test]
async fn navigate_and_complete_preserve_deterministic_order_when_secondary_is_faster() {
    let nav_caps = json!({"positionEncoding": "utf-8", "hoverProvider": true});
    let nav0 = fake_ok("s0", nav_caps.clone(), 150, json!({"contents": "from-s0"})).await;
    let nav1 = fake_ok("s1", nav_caps, 50, json!({"contents": "from-s1"})).await;
    let nav_reply = navigate::run(
        vec![Arc::clone(&nav0.client), Arc::clone(&nav1.client)],
        nav_req(NavKind::Hover),
        LibraryFiles::default(),
    )
    .await;
    assert_eq!(nav_reply.outcome, NavOutcome::Hover("from-s0".into()));

    let cmp_caps = json!({"positionEncoding": "utf-8", "completionProvider": {}});
    let cmp0 = fake_ok("s0", cmp_caps.clone(), 150, json!([{"label": "from-s0"}])).await;
    let cmp1 = fake_ok("s1", cmp_caps, 50, json!([{"label": "from-s1"}])).await;
    let cmp_reply = complete::run(
        vec![Arc::clone(&cmp0.client), Arc::clone(&cmp1.client)],
        cmp_req(),
    )
    .await;
    let CompletionOutcome::Items { entries, .. } = cmp_reply.outcome else {
        panic!("expected Items, got {:?}", cmp_reply.outcome);
    };
    assert_eq!(entries[0].label, "from-s0");
}

#[tokio::test]
async fn rename_and_format_fan_out_concurrently_and_cancel_secondary() {
    let uri = path_to_uri(&test_path()).unwrap();
    let edit_json = json!({
        "changes": {
            uri.0: [{
                "range": {"start": {"line": 0, "character": 3}, "end": {"line": 0, "character": 7}},
                "newText": "renamed"
            }]
        }
    });
    let r_caps = json!({"positionEncoding": "utf-8", "renameProvider": true});
    let r0 = fake_ok("s0", r_caps.clone(), 150, json!(null)).await;
    let r1 = fake_ok("s1", r_caps, 150, edit_json).await;
    let start = Instant::now();
    let reply = refactor::run(
        vec![Arc::clone(&r0.client), Arc::clone(&r1.client)],
        ref_req(RefactorOp::Rename("renamed".into())),
    )
    .await;
    let elapsed = start.elapsed();
    assert!(matches!(reply.outcome, RefactorOutcome::Edit(_)));
    assert!(elapsed < Duration::from_millis(250), "took {elapsed:?}");

    let f_caps = json!({"positionEncoding": "utf-8", "documentFormattingProvider": true});
    let fmt_edit = json!([{
        "range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 2}},
        "newText": "fn"
    }]);
    let f0 = fake_ok("s0", f_caps.clone(), 50, fmt_edit).await;
    let f1 = fake_ok("s1", f_caps, 500, json!([])).await;
    let settings = FormatSettings {
        tab_size: 4,
        insert_spaces: true,
        timeout: Duration::from_secs(2),
    };
    let start = Instant::now();
    let reply = refactor::run(
        vec![Arc::clone(&f0.client), Arc::clone(&f1.client)],
        ref_req(RefactorOp::Format(settings)),
    )
    .await;
    let elapsed = start.elapsed();
    assert!(matches!(reply.outcome, RefactorOutcome::Edit(_)));
    assert!(elapsed < Duration::from_millis(150), "took {elapsed:?}");
    wait_cancelled(&f1).await;
}

#[tokio::test]
async fn stale_error_aborts_secondary_and_sends_cancel() {
    let caps = json!({"positionEncoding": "utf-8", "hoverProvider": true});
    let s0 = fake_ok("s0", caps.clone(), 40, json!({"contents": "stale"})).await;
    let s1 = fake_ok("s1", caps, 500, json!({"contents": "slow"})).await;
    let uri = path_to_uri(&test_path()).unwrap();
    let _ = s0.client.did_close(uri);

    let start = Instant::now();
    let reply = navigate::run(
        vec![Arc::clone(&s0.client), Arc::clone(&s1.client)],
        nav_req(NavKind::Hover),
        LibraryFiles::default(),
    )
    .await;
    let elapsed = start.elapsed();
    assert_eq!(reply.outcome, NavOutcome::Stale);
    assert!(elapsed < Duration::from_millis(150), "took {elapsed:?}");
    wait_cancelled(&s1).await;
}

/// Regression: `ContentModified` from one server used to end the request,
/// so the others' good answers were lost.
#[tokio::test]
async fn one_server_calling_its_answer_stale_leaves_the_others() {
    const CONTENT_MODIFIED: i32 = -32801;
    let caps = json!({"positionEncoding": "utf-8", "hoverProvider": true,
        "completionProvider": {}, "documentFormattingProvider": true});
    for (delay_stale, delay_good) in [(0, 40), (40, 0)] {
        let pair = async |answer: Value| {
            let reply = ScriptReply::Error(CONTENT_MODIFIED.into(), "modified".into());
            let ver = BufferVersion(1);
            let stale = fake_server("stale", caps.clone(), delay_stale, reply, ver).await;
            let good = fake_ok("good", caps.clone(), delay_good, answer).await;
            vec![Arc::clone(&stale.client), Arc::clone(&good.client)]
        };
        let clients = pair(json!({"contents": "good"})).await;
        let hover = navigate::run(clients, nav_req(NavKind::Hover), LibraryFiles::default()).await;
        assert_eq!(hover.outcome, NavOutcome::Hover("good".into()));

        let clients = pair(json!([{"label": "good"}])).await;
        let items = complete::run(clients, cmp_req()).await;
        assert!(matches!(items.outcome, CompletionOutcome::Items { .. }));

        let edit = json!([{"range": {"start": {"line": 0, "character": 0},
            "end": {"line": 0, "character": 0}}, "newText": " "}]);
        let settings = FormatSettings {
            tab_size: 4,
            insert_spaces: true,
            timeout: Duration::from_secs(1),
        };
        let format = refactor::run(pair(edit).await, ref_req(RefactorOp::Format(settings))).await;
        assert!(matches!(format.outcome, RefactorOutcome::Edit(_)));
    }
}

#[tokio::test]
async fn fallback_outcome_precedence_is_preserved() {
    let ver = BufferVersion(1);
    let act_caps = json!({"positionEncoding": "utf-8", "codeActionProvider": true});
    let s0 = fake_ok("s0", act_caps.clone(), 10, json!([])).await;
    let s1 = fake_server(
        "s1",
        act_caps,
        10,
        ScriptReply::Error(-32603, "boom".into()),
        ver,
    )
    .await;
    let reply = refactor::run(
        vec![Arc::clone(&s0.client), Arc::clone(&s1.client)],
        ref_req(RefactorOp::ListActions { end: 3 }),
    )
    .await;
    assert_eq!(reply.outcome, RefactorOutcome::Nothing);

    let nav_caps = json!({"positionEncoding": "utf-8", "hoverProvider": true});
    let n0 = fake_ok("n0", nav_caps.clone(), 10, json!(null)).await;
    let n1 = fake_server(
        "n1",
        nav_caps,
        10,
        ScriptReply::Error(-32603, "boom".into()),
        ver,
    )
    .await;
    let nav_reply = navigate::run(
        vec![Arc::clone(&n0.client), Arc::clone(&n1.client)],
        nav_req(NavKind::Hover),
        LibraryFiles::default(),
    )
    .await;
    assert!(matches!(nav_reply.outcome, NavOutcome::Failed(_)));
}
