//! Regression tests for direct JSON-RPC encoding and shared multi-server frames.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use ropey::Rope;
use ruvi_core::buffer::Buffer;
use ruvi_core::coords::ByteIdx;
use ruvi_core::tx::{BufferVersion, ChangeSet, Edit, Transaction, TxOrigin};
use serde::Serialize;
use serde_json::{Value, json};
use tokio::io::{DuplexStream, ReadHalf, WriteHalf};

use super::sync_docs::Documents;
use super::sync_types::{DocUpdate, SyncCommand};
use super::uri::path_to_uri;
use super::{
    ClientOptions, Connection, LspClient, LspManager, ServerCommand, ServerDefinition, ServerKey,
};
use crate::codec::{FrameReader, FrameWriter};
use crate::jsonrpc::{
    Message, RequestId, ResponseError, encode_notification, encode_request, encode_response,
    error_codes,
};

struct MockPeer {
    reader: FrameReader<ReadHalf<DuplexStream>>,
    writer: FrameWriter<WriteHalf<DuplexStream>>,
}

impl MockPeer {
    async fn recv_raw(&mut self) -> Vec<u8> {
        tokio::time::timeout(Duration::from_secs(5), self.reader.read_frame())
            .await
            .expect("timed out waiting for frame")
            .unwrap()
            .expect("peer closed stream")
    }

    async fn recv(&mut self) -> Message {
        Message::from_slice(&self.recv_raw().await).unwrap()
    }

    async fn send(&mut self, message: Message) {
        self.writer.write_frame(&message.to_vec()).await.unwrap();
    }

    async fn expect_notification(&mut self, method: &str) -> (Vec<u8>, Value) {
        let raw = self.recv_raw().await;
        match Message::from_slice(&raw).unwrap() {
            Message::Notification(note) if note.method == method => (raw, note.params.unwrap()),
            other => panic!("expected notification {method}, got {other:?}"),
        }
    }
}

async fn spawn_mock_client(
    name: &str,
    root: &Path,
    capabilities: Value,
) -> (LspClient, super::IncomingReceiver, MockPeer) {
    let (client_end, server_end) = tokio::io::duplex(64 * 1024);
    let (client_read, client_write) = tokio::io::split(client_end);
    let (server_read, server_write) = tokio::io::split(server_end);
    let mut peer = MockPeer {
        reader: FrameReader::new(server_read),
        writer: FrameWriter::new(server_write),
    };
    let options = ClientOptions {
        server_name: name.to_owned(),
        root: root.to_path_buf(),
        initialization_options: None,
    };
    let handshake = async {
        let Message::Request(req) = peer.recv().await else {
            panic!("expected initialize request");
        };
        assert_eq!(req.method, "initialize");
        peer.send(Message::response_ok(
            req.id,
            json!({ "capabilities": capabilities }),
        ))
        .await;
        peer.expect_notification("initialized").await;
    };
    let (started, ()) = tokio::join!(
        LspClient::initialize(client_read, client_write, options),
        handshake
    );
    let (client, incoming) = started.unwrap();
    (client, incoming, peer)
}

fn dummy_def(name: &str) -> ServerDefinition {
    ServerDefinition {
        name: name.to_owned(),
        command: ServerCommand {
            program: PathBuf::from("unused"),
            args: Vec::new(),
        },
        languages: vec!["rust".into()],
        root_markers: Vec::new(),
        initialization_options: None,
        settings: None,
    }
}

fn apply_edit(buf: &mut Buffer, start: usize, end: usize, replacement: &str) {
    let edits = vec![Edit::new(ByteIdx(start), ByteIdx(end), replacement)];
    let changes = ChangeSet::from_edits(edits, buf.rope()).unwrap();
    buf.commit(Transaction::new(changes, None, None, None, TxOrigin::User))
        .unwrap();
}

struct MultiServerRig {
    _dir: tempfile::TempDir,
    file: PathBuf,
    uri: lsp_types::Uri,
    docs: Documents,
    clients: [Arc<LspClient>; 4],
    peers: [MockPeer; 4],
}

async fn setup_multi_server_rig() -> MultiServerRig {
    let dir = tempfile::tempdir().unwrap();
    let root = std::path::absolute(dir.path()).unwrap();
    let file = root.join("lib.rs");
    let uri = path_to_uri(&file).unwrap();

    let (full_a, inc_a, peer_a) = spawn_mock_client(
        "full-a",
        &root,
        json!({ "textDocumentSync": { "openClose": true, "change": 1, "save": { "includeText": true } } }),
    )
    .await;
    let (full_b, inc_b, peer_b) = spawn_mock_client(
        "full-b",
        &root,
        json!({ "textDocumentSync": { "openClose": true, "change": 1, "save": { "includeText": false } } }),
    )
    .await;
    let (incr, inc_i, peer_i) = spawn_mock_client(
        "incr",
        &root,
        json!({
            "positionEncoding": "utf-16",
            "textDocumentSync": { "openClose": true, "change": 2, "save": { "includeText": true } }
        }),
    )
    .await;
    let (none, inc_n, peer_n) = spawn_mock_client(
        "none",
        &root,
        json!({ "textDocumentSync": { "openClose": true, "change": 0 } }),
    )
    .await;

    let defs = ["full-a", "full-b", "incr", "none"]
        .into_iter()
        .map(dummy_def)
        .collect();
    let (mut manager, _events) = LspManager::new(defs, Arc::new(|_: &Path| true));
    let key = |name: &str| ServerKey {
        name: name.to_owned(),
        root: root.clone(),
    };
    let clients = [
        manager.insert_client(key("full-a"), full_a, inc_a, None),
        manager.insert_client(key("full-b"), full_b, inc_b, None),
        manager.insert_client(key("incr"), incr, inc_i, None),
        manager.insert_client(key("none"), none, inc_n, None),
    ];
    MultiServerRig {
        _dir: dir,
        file,
        uri,
        docs: Documents::new(manager),
        clients,
        peers: [peer_a, peer_b, peer_i, peer_n],
    }
}

#[tokio::test]
async fn multi_server_fanout_shares_frames_and_preserves_per_server_policies() {
    let MultiServerRig {
        _dir,
        file,
        uri,
        mut docs,
        clients: [ca, cb, ci, cn],
        peers: [mut peer_a, mut peer_b, mut peer_i, mut peer_n],
    } = setup_multi_server_rig().await;

    // 1. Open: all four servers receive identical pre-encoded didOpen bytes and track version 1.
    let mut buf = Buffer::from_text("let s = \"🦀\";\n");
    let v1 = buf.version();
    docs.handle(SyncCommand::Open {
        path: file.clone(),
        language: "rust".into(),
        version: v1,
        text: buf.rope().clone(),
    })
    .await;
    let (raw_a, open_a) = peer_a.expect_notification("textDocument/didOpen").await;
    let (raw_b, _) = peer_b.expect_notification("textDocument/didOpen").await;
    let (raw_i, _) = peer_i.expect_notification("textDocument/didOpen").await;
    let (raw_n, _) = peer_n.expect_notification("textDocument/didOpen").await;
    assert_eq!((&raw_a, &raw_a, &raw_a), (&raw_b, &raw_i, &raw_n));
    assert_eq!(open_a["textDocument"]["text"], "let s = \"🦀\";\n");
    for c in [&ca, &cb, &ci, &cn] {
        assert_eq!(c.document_version(&uri), Some(0));
    }

    // 2. Incremental change after a 4-byte emoji (UTF-16 column differs from UTF-8 byte offset).
    apply_edit(&mut buf, 14, 15, "!");
    let v2 = buf.version();
    let changes: Vec<_> = buf.changes_since(v1).unwrap().cloned().collect();
    docs.handle(SyncCommand::Change {
        path: file.clone(),
        version: v2,
        update: DocUpdate::Incremental(changes),
    })
    .await;
    let (chg_a, params_a) = peer_a.expect_notification("textDocument/didChange").await;
    let (chg_b, _) = peer_b.expect_notification("textDocument/didChange").await;
    let (_, params_i) = peer_i.expect_notification("textDocument/didChange").await;
    assert_eq!(chg_a, chg_b);
    assert_eq!(params_a["contentChanges"][0]["text"], "let s = \"🦀\"!\n");
    assert_eq!(
        params_i["contentChanges"][0]["range"]["start"],
        json!({ "line": 0, "character": 12 })
    );
    assert_eq!(params_i["contentChanges"][0]["text"], "!");
    for c in [&ca, &cb, &ci] {
        assert_eq!(c.document_version(&uri), Some(1));
    }

    // 3. Full update: full-a, full-b, and incr all share one pre-encoded frame.
    let full_rope = Rope::from_str("fn main() {}\n");
    docs.handle(SyncCommand::Change {
        path: file.clone(),
        version: BufferVersion(3),
        update: DocUpdate::Full(full_rope.clone()),
    })
    .await;
    let (full_a, _) = peer_a.expect_notification("textDocument/didChange").await;
    let (full_b, _) = peer_b.expect_notification("textDocument/didChange").await;
    let (full_i, _) = peer_i.expect_notification("textDocument/didChange").await;
    assert_eq!((&full_a, &full_a), (&full_b, &full_i));
    for c in [&ca, &cb, &ci] {
        assert_eq!(c.document_version(&uri), Some(3));
    }

    // 4. Save: full-a and incr share the with-text frame; full-b gets without-text; none gets none.
    docs.handle(SyncCommand::Save {
        path: file.clone(),
        text: full_rope,
    })
    .await;
    let (save_a, save_params_a) = peer_a.expect_notification("textDocument/didSave").await;
    let (_, save_params_b) = peer_b.expect_notification("textDocument/didSave").await;
    let (save_i, _) = peer_i.expect_notification("textDocument/didSave").await;
    assert_eq!(save_a, save_i);
    assert_eq!(save_params_a["text"], "fn main() {}\n");
    assert!(save_params_b.get("text").is_none());

    // 5. Close: `none` receives didClose immediately (proving it got neither didChange nor didSave).
    docs.handle(SyncCommand::Close { path: file }).await;
    peer_n.expect_notification("textDocument/didClose").await;
}

#[tokio::test]
async fn connection_typed_raw_and_cancel_guard_wire_format() {
    #[derive(Serialize)]
    struct Ping<'a> {
        msg: &'a str,
    }
    let (client_end, server_end) = tokio::io::duplex(4096);
    let (client_read, client_write) = tokio::io::split(client_end);
    let (server_read, server_write) = tokio::io::split(server_end);
    let mut peer = MockPeer {
        reader: FrameReader::new(server_read),
        writer: FrameWriter::new(server_write),
    };
    let (conn, _incoming) = Connection::start(client_read, client_write);

    // Typed notification + shared raw notification.
    conn.notify_typed("test/ping", Some(&Ping { msg: "hi" }))
        .unwrap();
    let shared: Arc<[u8]> = Arc::from(encode_notification("test/raw", Some(&Ping { msg: "raw" })));
    conn.notify_raw(Arc::clone(&shared)).unwrap();
    conn.notify_raw(Arc::clone(&shared)).unwrap();

    let (_, p1) = peer.expect_notification("test/ping").await;
    assert_eq!(p1, json!({ "msg": "hi" }));
    let (r1, _) = peer.expect_notification("test/raw").await;
    let (r2, _) = peer.expect_notification("test/raw").await;
    assert_eq!(r1, shared.as_ref());
    assert_eq!(r2, shared.as_ref());

    // Dropping an in-flight typed request sends `$/cancelRequest` with the exact request id.
    let req_id = {
        let fut = conn.request_typed("test/slow", Some(&Ping { msg: "wait" }));
        tokio::pin!(fut);
        tokio::select! {
            _ = &mut fut => panic!("request should still be pending"),
            msg = peer.recv() => match msg {
                Message::Request(req) => req.id,
                other => panic!("expected request, got {other:?}"),
            }
        }
    };
    let (_, cancel_params) = peer.expect_notification("$/cancelRequest").await;
    assert_eq!(cancel_params, json!({ "id": req_id }));
    assert_eq!(conn.pending_requests(), 0);
}

#[test]
fn direct_encoders_produce_valid_jsonrpc_frames() {
    #[derive(Serialize)]
    struct HoverLike<'a> {
        uri: &'a str,
        line: u32,
    }
    let payload = HoverLike {
        uri: "file:///a.rs",
        line: 4,
    };
    let expected = json!({"uri": "file:///a.rs", "line": 4});
    assert_eq!(
        Message::from_slice(&encode_request(
            &RequestId::Number(11),
            "textDocument/hover",
            Some(&payload)
        ))
        .unwrap(),
        Message::request(11, "textDocument/hover", Some(expected.clone()))
    );
    assert_eq!(
        Message::from_slice(&encode_request::<()>(
            &RequestId::String("r-1".into()),
            "shutdown",
            None
        ))
        .unwrap(),
        Message::request(RequestId::String("r-1".into()), "shutdown", None)
    );
    assert_eq!(
        Message::from_slice(&encode_notification("textDocument/didSave", Some(&payload))).unwrap(),
        Message::notification("textDocument/didSave", Some(expected.clone()))
    );
    assert_eq!(
        Message::from_slice(&encode_response(Some(&RequestId::Number(11)), Ok(&payload))).unwrap(),
        Message::response_ok(RequestId::Number(11), expected)
    );
    let err = ResponseError::new(error_codes::INVALID_PARAMS, "bad params");
    assert_eq!(
        Message::from_slice(&encode_response::<()>(None, Err(&err))).unwrap(),
        Message::response_err(None, err)
    );
}
