//! Tests against a scripted in-memory language server.

use std::path::PathBuf;
use std::time::Duration;

use lsp_types::HoverRequest;
use lsp_types::{
    HoverParams, Position, TextDocumentIdentifier, TextDocumentPositionParams, Uri,
    WorkDoneProgressParams,
};
use ruvi_core::tx::BufferVersion;
use serde_json::{Value, json};
use tokio::io::{DuplexStream, ReadHalf, WriteHalf};

use super::*;
use crate::codec::{FrameReader, FrameWriter};
use crate::jsonrpc::{Message, RequestId, ResponseError, error_codes};

/// The server end of an in-memory pipe, driven step by step by the test.
pub struct MockServer {
    reader: FrameReader<ReadHalf<DuplexStream>>,
    writer: FrameWriter<WriteHalf<DuplexStream>>,
}

impl MockServer {
    async fn recv(&mut self) -> Message {
        let body = tokio::time::timeout(Duration::from_secs(5), self.reader.read_frame())
            .await
            .expect("timed out waiting for the client")
            .unwrap()
            .expect("client closed the stream");
        Message::from_slice(&body).unwrap()
    }

    async fn send(&mut self, message: Message) {
        self.writer.write_frame(&message.to_vec()).await.unwrap();
    }

    async fn expect_request(&mut self, method: &str) -> (RequestId, Option<Value>) {
        match self.recv().await {
            Message::Request(req) if req.method == method => (req.id, req.params),
            other => panic!("expected request {method}, got {other:?}"),
        }
    }

    async fn expect_notification(&mut self, method: &str) -> Option<Value> {
        match self.recv().await {
            Message::Notification(note) if note.method == method => note.params,
            other => panic!("expected notification {method}, got {other:?}"),
        }
    }
}

fn options() -> ClientOptions {
    ClientOptions {
        server_name: "mock".into(),
        root: PathBuf::from(if cfg!(windows) {
            r"C:\work\proj"
        } else {
            "/work/proj"
        }),
        initialization_options: Some(json!({"check": "clippy"})),
    }
}

/// Starts a client against a mock server answering `initialize` with
/// `capabilities`, and returns both ends after the handshake.
pub async fn connect(capabilities: Value) -> (LspClient, IncomingReceiver, MockServer, Value) {
    let (client_end, server_end) = tokio::io::duplex(1024);
    let (client_read, client_write) = tokio::io::split(client_end);
    let (server_read, server_write) = tokio::io::split(server_end);
    let mut server = MockServer {
        reader: FrameReader::new(server_read),
        writer: FrameWriter::new(server_write),
    };
    let handshake = async {
        let (id, params) = server.expect_request("initialize").await;
        server
            .send(Message::response_ok(
                id,
                json!({"capabilities": capabilities, "serverInfo": {"name": "mock-ls", "version": "1"}}),
            ))
            .await;
        server.expect_notification("initialized").await;
        params.unwrap()
    };
    let (started, init_params) = tokio::join!(
        LspClient::initialize(client_read, client_write, options()),
        handshake
    );
    let (client, incoming) = started.unwrap();
    (client, incoming, server, init_params)
}

fn uri() -> Uri {
    Uri::from("file:///work/proj/src/main.rs")
}

fn hover_params() -> HoverParams {
    HoverParams {
        text_document_position_params: TextDocumentPositionParams {
            text_document: TextDocumentIdentifier { uri: uri() },
            position: Position::new(0, 3),
        },
        work_done_progress_params: WorkDoneProgressParams::default(),
    }
}

#[tokio::test]
async fn initialize_handshake_offers_and_negotiates_encoding() {
    let (client, _incoming, _server, params) = connect(json!({"positionEncoding": "utf-8"})).await;
    assert_eq!(
        params["capabilities"]["general"]["positionEncodings"],
        json!(["utf-8", "utf-16", "utf-32"])
    );
    assert_eq!(params["clientInfo"]["name"], "ruvi");
    assert_eq!(params["initializationOptions"], json!({"check": "clippy"}));
    assert_eq!(params["workspaceFolders"][0]["name"], "proj");
    assert_eq!(params["processId"], json!(std::process::id()));
    assert_eq!(client.position_encoding(), PositionEncoding::Utf8);
    assert_eq!(client.server_info().unwrap().name, "mock-ls");

    let (client, _incoming, _server, _) = connect(json!({})).await;
    assert_eq!(client.position_encoding(), PositionEncoding::Utf16);
}

#[tokio::test]
async fn typed_request_round_trip() {
    let (client, _incoming, mut server, _) = connect(json!({"hoverProvider": true})).await;
    let request = client.request::<HoverRequest>(hover_params());
    let serve = async {
        let (id, params) = server.expect_request("textDocument/hover").await;
        assert_eq!(
            params.unwrap()["position"],
            json!({"line": 0, "character": 3})
        );
        server
            .send(Message::response_ok(
                id,
                json!({"contents": {"kind": "markdown", "value": "`fn main()`"}}),
            ))
            .await;
    };
    let (hover, ()) = tokio::join!(request, serve);
    let hover = hover.unwrap().unwrap();
    assert!(matches!(
        hover.contents,
        lsp_types::Contents::MarkupContent(ref m) if m.value == "`fn main()`"
    ));

    // `null` results decode to `None`.
    let request = client.request::<HoverRequest>(hover_params());
    let serve = async {
        let (id, _) = server.expect_request("textDocument/hover").await;
        server.send(Message::response_ok(id, Value::Null)).await;
    };
    let (hover, ()) = tokio::join!(request, serve);
    assert_eq!(hover.unwrap(), None);
    assert_eq!(client.connection().pending_requests(), 0);
}

#[tokio::test]
async fn responses_are_routed_by_id_out_of_order() {
    let (client, _incoming, mut server, _) = connect(json!({})).await;
    let conn = client.connection();
    let first = conn.request("custom/a", None);
    let second = conn.request("custom/b", None);
    let serve = async {
        let (id_a, _) = server.expect_request("custom/a").await;
        let (id_b, _) = server.expect_request("custom/b").await;
        server.send(Message::response_ok(id_b, json!("b"))).await;
        server.send(Message::response_ok(id_a, json!("a"))).await;
    };
    let (a, b, ()) = tokio::join!(first, second, serve);
    assert_eq!((a.unwrap(), b.unwrap()), (json!("a"), json!("b")));
}

#[tokio::test]
async fn dropping_a_request_sends_cancel_and_ignores_the_late_answer() {
    let (client, _incoming, mut server, _) = connect(json!({})).await;
    let id = {
        let request = client.request::<HoverRequest>(hover_params());
        tokio::pin!(request);
        // Poll once so the request is sent, then drop it.
        let (id, _) = tokio::select! {
            _ = &mut request => unreachable!("server has not answered"),
            got = server.expect_request("textDocument/hover") => got,
        };
        id
    };
    assert_eq!(client.connection().pending_requests(), 0);
    let params = server.expect_notification("$/cancelRequest").await.unwrap();
    assert_eq!(RequestId::Number(params["id"].as_i64().unwrap()), id);

    // A late answer for the cancelled id is ignored; the connection still works.
    server
        .send(Message::response_err(
            Some(id),
            ResponseError::new(error_codes::REQUEST_CANCELLED, "cancelled"),
        ))
        .await;
    let request = client.connection().request("custom/ping", None);
    let serve = async {
        let (id, _) = server.expect_request("custom/ping").await;
        server.send(Message::response_ok(id, json!("pong"))).await;
    };
    let (pong, ()) = tokio::join!(request, serve);
    assert_eq!(pong.unwrap(), json!("pong"));
}

#[tokio::test]
async fn cancellation_codes_map_to_errors() {
    let (client, _incoming, mut server, _) = connect(json!({})).await;
    for (code, expected) in [
        (error_codes::REQUEST_CANCELLED, RequestError::Cancelled),
        (error_codes::SERVER_CANCELLED, RequestError::Cancelled),
        (error_codes::CONTENT_MODIFIED, RequestError::Stale),
        (
            error_codes::INTERNAL_ERROR,
            RequestError::Server(ResponseError::new(error_codes::INTERNAL_ERROR, "boom")),
        ),
    ] {
        let request = client.connection().request("custom/x", None);
        let serve = async {
            let (id, _) = server.expect_request("custom/x").await;
            server
                .send(Message::response_err(
                    Some(id),
                    ResponseError::new(code, "boom"),
                ))
                .await;
        };
        let (result, ()) = tokio::join!(request, serve);
        assert_eq!(result.unwrap_err(), expected);
    }
}

#[tokio::test]
async fn document_requests_drop_results_for_old_versions() {
    let (client, _incoming, mut server, _) = connect(json!({})).await;
    client
        .did_open(uri(), "rust", BufferVersion(1), "fn main() {}\n".into())
        .unwrap();
    let opened = server
        .expect_notification("textDocument/didOpen")
        .await
        .unwrap();
    assert_eq!(opened["textDocument"]["version"], 1);
    assert_eq!(opened["textDocument"]["languageId"], "rust");

    let doc = uri();
    // Fresh: the version did not change while the server worked.
    let request = client.document_request::<HoverRequest>(&doc, BufferVersion(1), hover_params());
    let serve = async {
        let (id, _) = server.expect_request("textDocument/hover").await;
        server.send(Message::response_ok(id, Value::Null)).await;
    };
    let (fresh, ()) = tokio::join!(request, serve);
    assert_eq!(fresh.unwrap(), None);

    // Stale: the user typed before the answer came back.
    let request = client.document_request::<HoverRequest>(&doc, BufferVersion(1), hover_params());
    let serve = async {
        let (id, _) = server.expect_request("textDocument/hover").await;
        client
            .did_change(
                uri(),
                BufferVersion(2),
                vec![lsp_types::TextDocumentContentChangeEvent::TextDocumentContentChangeWholeDocument(
                    lsp_types::TextDocumentContentChangeWholeDocument::new("fn main() { }\n".into()),
                )],
            )
            .unwrap();
        let changed = server
            .expect_notification("textDocument/didChange")
            .await
            .unwrap();
        assert_eq!(changed["textDocument"]["version"], 2);
        server.send(Message::response_ok(id, Value::Null)).await;
    };
    let (stale, ()) = tokio::join!(request, serve);
    assert_eq!(stale.unwrap_err(), RequestError::Stale);

    client.did_close(uri()).unwrap();
    server.expect_notification("textDocument/didClose").await;
    assert_eq!(client.document_version(&uri()), None);
}

#[tokio::test]
async fn server_requests_and_notifications_reach_the_incoming_mailbox() {
    let (client, mut incoming, mut server, _) = connect(json!({})).await;
    server
        .send(Message::notification(
            "textDocument/publishDiagnostics",
            Some(json!({"uri": "file:///work/proj/src/main.rs", "diagnostics": []})),
        ))
        .await;
    server
        .send(Message::request(
            RequestId::String("cfg-1".into()),
            "workspace/configuration",
            Some(json!({"items": []})),
        ))
        .await;

    let Some(Incoming::Notification(note)) = incoming.recv().await else {
        panic!("expected a notification");
    };
    assert_eq!(note.method, "textDocument/publishDiagnostics");
    let Some(Incoming::Request(req)) = incoming.recv().await else {
        panic!("expected a request");
    };
    assert_eq!(req.method, "workspace/configuration");

    client.respond(&req.id, Ok(&json!([]))).unwrap();
    assert_eq!(
        server.recv().await,
        Message::response_ok(RequestId::String("cfg-1".into()), json!([]))
    );
}

#[tokio::test]
async fn a_progress_flood_leaves_one_report_per_token() {
    let (_client, mut incoming, mut server, _) = connect(json!({})).await;
    for n in 0..10_000 {
        server
            .send(Message::notification(
                "$/progress",
                Some(json!({"token": "rustAnalyzer/Indexing", "value": {"kind": "report", "percentage": n}})),
            ))
            .await;
    }
    // A request is never coalesced, so it marks the end of the flood.
    server
        .send(Message::request(
            RequestId::Number(1),
            "workspace/applyEdit",
            Some(json!({"edit": {}})),
        ))
        .await;
    tokio::time::timeout(Duration::from_secs(5), async {
        while incoming.len() < 2 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the client never read the flood");

    assert_eq!(incoming.len(), 2);
    let Some(Incoming::Notification(note)) = incoming.recv().await else {
        panic!("expected the progress report");
    };
    assert_eq!(note.params.unwrap()["value"]["percentage"], 9_999);
    let Some(Incoming::Request(req)) = incoming.recv().await else {
        panic!("expected the request");
    };
    assert_eq!(req.method, "workspace/applyEdit");
}

#[tokio::test]
async fn did_save_follows_the_static_save_option() {
    let text = ropey::Rope::from_str("fn main() {}\n");

    // No save option: nothing is sent, so the next message is the marker.
    let (client, _incoming, mut server, _) = connect(json!({"textDocumentSync": 2})).await;
    client.did_save(uri(), &text).unwrap();
    client.notify::<lsp_types::ExitNotification>(&()).unwrap();
    server.expect_notification("exit").await;

    let (client, _incoming, mut server, _) =
        connect(json!({"textDocumentSync": {"save": {"includeText": true}}})).await;
    client.did_save(uri(), &text).unwrap();
    let params = server
        .expect_notification("textDocument/didSave")
        .await
        .unwrap();
    assert_eq!(params["textDocument"]["uri"], uri().0);
    assert_eq!(params["text"], "fn main() {}\n");

    let (client, _incoming, mut server, _) =
        connect(json!({"textDocumentSync": {"save": true}})).await;
    client.did_save(uri(), &text).unwrap();
    let params = server
        .expect_notification("textDocument/didSave")
        .await
        .unwrap();
    assert!(params.get("text").is_none());
}

#[tokio::test]
async fn server_exit_fails_pending_requests() {
    let (client, mut incoming, mut server, _) = connect(json!({})).await;
    let request = client.connection().request("custom/slow", None);
    let serve = async {
        server.expect_request("custom/slow").await;
        drop(server);
    };
    let (result, ()) = tokio::join!(request, serve);
    assert_eq!(result.unwrap_err(), RequestError::Closed);
    assert!(incoming.recv().await.is_none());
    assert!(client.connection().is_closed());
}

#[tokio::test]
async fn shutdown_sends_shutdown_then_exit() {
    let (client, _incoming, mut server, _) = connect(json!({})).await;
    let serve = async {
        let (id, _) = server.expect_request("shutdown").await;
        server.send(Message::response_ok(id, Value::Null)).await;
        server.expect_notification("exit").await;
    };
    tokio::join!(client.shutdown(), serve);
}

#[tokio::test]
async fn spawn_reports_missing_programs() {
    let command = ServerCommand {
        program: PathBuf::from("ruvi-test-no-such-language-server"),
        args: vec!["--stdio".into()],
    };
    let mut opts = options();
    opts.root = std::env::temp_dir();
    let timeout = client::INITIALIZE_TIMEOUT;
    let err = LspClient::spawn_with_timeout(&command, opts, timeout)
        .await
        .unwrap_err();
    assert!(matches!(err, StartError::Spawn { .. }), "{err}");

    let mut bad = options();
    bad.root = PathBuf::from("relative");
    let err = LspClient::spawn_with_timeout(&command, bad, timeout)
        .await
        .unwrap_err();
    assert!(matches!(err, StartError::BadRoot(_)), "{err}");
}

// ---- manager ----

mod manager_tests {
    use std::path::Path;
    use std::sync::Arc;

    use super::*;
    use crate::jsonrpc::Request;
    use crate::lsp::manager::{StartOutcome, default_response, find_root};

    fn definition(name: &str, languages: &[&str], program: &str) -> ServerDefinition {
        ServerDefinition {
            name: name.into(),
            command: ServerCommand {
                program: program.into(),
                args: Vec::new(),
            },
            languages: languages.iter().map(|l| (*l).to_owned()).collect(),
            root_markers: vec!["Cargo.toml".into()],
            initialization_options: None,
            settings: None,
        }
    }

    #[test]
    fn roots_come_from_markers_cargo_workspaces_and_git() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let ws = root.join("ws");
        let member = ws.join("crates/member");
        std::fs::create_dir_all(member.join("src")).unwrap();
        std::fs::create_dir_all(ws.join(".git")).unwrap();
        std::fs::write(
            ws.join("Cargo.toml"),
            "[workspace]\nmembers = [\"crates/*\"]\n",
        )
        .unwrap();
        std::fs::write(member.join("Cargo.toml"), "[package]\nname = \"member\"\n").unwrap();
        let file = member.join("src/lib.rs");
        std::fs::write(&file, "").unwrap();

        let cargo = vec!["Cargo.toml".to_owned()];
        assert_eq!(
            find_root(&file, &cargo),
            ws,
            "member crates share the workspace root"
        );
        let lua = vec![".luarc.json".to_owned()];
        assert_eq!(find_root(&file, &lua), ws, "no marker: nearest .git");
        std::fs::write(member.join(".luarc.json"), "{}").unwrap();
        assert_eq!(find_root(&file, &lua), member);

        let loose = root.join("loose");
        std::fs::create_dir_all(&loose).unwrap();
        assert_eq!(
            find_root(&loose.join("a.lua"), &lua),
            loose,
            "fallback: the file's directory"
        );
    }

    #[test]
    fn routine_server_requests_are_answered() {
        let req = |method: &str, params: Option<Value>| Request {
            id: RequestId::Number(1),
            method: method.into(),
            params,
        };
        let settings = json!({"Lua": {"runtime": {"version": "LuaJIT"}, "workspace": {"checkThirdParty": false}}});
        let config = req(
            "workspace/configuration",
            Some(json!({"items": [{"section": "Lua.runtime"}, {"section": "Lua.missing"}, {}]})),
        );
        assert_eq!(
            default_response(&config, Some(&settings)),
            Some(Ok(json!([{"version": "LuaJIT"}, null, settings])))
        );
        assert_eq!(
            default_response(&config, None),
            Some(Ok(json!([null, null, null])))
        );
        assert_eq!(
            default_response(&req("window/workDoneProgress/create", None), None),
            Some(Ok(Value::Null))
        );
        assert_eq!(
            default_response(&req("client/registerCapability", None), None),
            Some(Ok(Value::Null))
        );
        assert_eq!(
            default_response(&req("workspace/applyEdit", None), None),
            None
        );
        assert_eq!(
            default_response(&req("window/showMessageRequest", None), None),
            None
        );
    }

    #[tokio::test]
    async fn untrusted_roots_start_nothing_and_failures_are_remembered() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        std::fs::write(root.join("Cargo.toml"), "[package]\n").unwrap();
        let file = root.join("main.rs");
        let defs = vec![
            definition("ra", &["rust"], "ruvi-test-no-such-ra"),
            definition("other", &["rust"], "ruvi-test-no-such-other"),
            definition("lua_ls", &["lua"], "lua-language-server"),
        ];

        let (mut manager, _events) = LspManager::new(defs.clone(), Arc::new(|_: &Path| false));
        assert_eq!(manager.servers_for("rust").count(), 2);
        let outcomes = manager.attach_for_test(&file, "rust").await;
        assert_eq!(outcomes.len(), 2);
        for outcome in &outcomes {
            let StartOutcome::Untrusted(key) = outcome else {
                panic!("expected Untrusted, got {outcome:?}");
            };
            assert_eq!(key.root, root);
        }
        assert_eq!(manager.clients().count(), 0);
        assert!(manager.attach_for_test(&file, "markdown").await.is_empty());

        let trusted = root.clone();
        let (mut manager, _events) =
            LspManager::new(defs, Arc::new(move |r: &Path| r.starts_with(&trusted)));
        let outcomes = manager.attach_for_test(&file, "rust").await;
        assert!(
            outcomes.iter().all(
                |o| matches!(o, StartOutcome::Failed(_, why) if why.contains("could not start"))
            ),
            "{outcomes:?}"
        );
        let StartOutcome::Failed(key, _) = &outcomes[0] else {
            unreachable!()
        };
        // Remembered: no second spawn attempt until forgotten.
        let again = manager.attach_for_test(&file, "rust").await;
        assert!(matches!(&again[0], StartOutcome::CachedFailure));
        manager.forget_failure(key);
        assert_eq!(manager.clients().count(), 0);
    }

    #[tokio::test]
    async fn running_servers_are_reused_and_their_messages_routed() {
        let (client, incoming, mut server, _) = connect(json!({})).await;
        let root = PathBuf::from("/work/proj");
        let key = ServerKey {
            name: "ra".into(),
            root: root.clone(),
        };
        let (mut manager, mut events) = LspManager::new(
            vec![definition("ra", &["rust"], "ruvi-test-no-such-ra")],
            Arc::new(|_: &Path| true),
        );
        let settings = json!({"rust-analyzer": {"check": {"command": "clippy"}}});
        let shared = manager.insert_client(key.clone(), client, incoming, Some(settings.clone()));
        let sent = server
            .expect_notification("workspace/didChangeConfiguration")
            .await
            .unwrap();
        assert_eq!(sent["settings"], settings);

        // A file anywhere under the running root reuses it, nearer markers or not.
        let outcomes = manager
            .attach_for_test(&root.join("crates/x/src/lib.rs"), "rust")
            .await;
        let [StartOutcome::Attached(got_key, got)] = outcomes.as_slice() else {
            panic!("{outcomes:?}");
        };
        assert_eq!(got_key, &key);
        assert!(Arc::ptr_eq(got, &shared));

        // Routine requests are answered without the editor...
        server
            .send(Message::request(
                RequestId::Number(40),
                "workspace/configuration",
                Some(json!({"items": [{"section": "rust-analyzer"}]})),
            ))
            .await;
        assert_eq!(
            server.recv().await,
            Message::response_ok(RequestId::Number(40), json!([settings["rust-analyzer"]]))
        );
        // Registrations are applied to the client before they are answered.
        assert_eq!(shared.save_policy(), None);
        server
            .send(Message::request(
                RequestId::Number(41),
                "client/registerCapability",
                Some(json!({"registrations": [{
                    "id": "save-1",
                    "method": "textDocument/didSave",
                    "registerOptions": {"includeText": false, "documentSelector": null},
                }]})),
            ))
            .await;
        assert_eq!(
            server.recv().await,
            Message::response_ok(RequestId::Number(41), Value::Null)
        );
        assert!(shared.is_registered("textDocument/didSave"));
        shared.did_save(uri(), &ropey::Rope::from_str("x")).unwrap();
        server.expect_notification("textDocument/didSave").await;
        server
            .send(Message::request(
                RequestId::Number(42),
                "client/unregisterCapability",
                Some(json!({"unregisterations": [{"id": "save-1", "method": "textDocument/didSave"}]})),
            ))
            .await;
        assert_eq!(
            server.recv().await,
            Message::response_ok(RequestId::Number(42), Value::Null)
        );
        assert!(!shared.is_registered("textDocument/didSave"));

        // ...everything else reaches the editor tagged with its server.
        server
            .send(Message::notification(
                "window/logMessage",
                Some(json!({"type": 3, "message": "hi"})),
            ))
            .await;
        let (from, message) = events.recv().await.unwrap();
        assert_eq!(from, key);
        assert!(matches!(
            message,
            crate::lsp::ServerEvent::Message(Incoming::Notification(n)) if n.method == "window/logMessage"
        ));

        drop(outcomes);
        drop(shared);
        let stop = manager.stop_all();
        let serve = async {
            let (id, _) = server.expect_request("shutdown").await;
            server.send(Message::response_ok(id, Value::Null)).await;
            server.expect_notification("exit").await;
        };
        tokio::join!(stop, serve);
        assert_eq!(manager.clients().count(), 0);
    }
}

#[tokio::test]
async fn editor_events_reach_the_server_as_open_change_save_close() {
    use std::sync::Arc;

    use ropey::Rope;
    use ruvi_core::buffer::Buffer;
    use ruvi_core::coords::ByteIdx;
    use ruvi_core::tx::{ChangeSet, Edit, Transaction, TxOrigin};

    use super::manager::{LspManager, ServerDefinition, ServerKey};
    use super::sync::{DocUpdate, Documents, SyncCommand};

    let (client, incoming, mut server, _) = connect(json!({
        "positionEncoding": "utf-8",
        "textDocumentSync": {"openClose": true, "change": 2, "save": {"includeText": false}}
    }))
    .await;
    let definition = ServerDefinition {
        name: "mock".into(),
        command: ServerCommand {
            program: "mock".into(),
            args: vec![],
        },
        languages: vec!["rust".into()],
        root_markers: vec![],
        initialization_options: None,
        settings: None,
    };
    let (mut manager, _events) =
        LspManager::new(vec![definition], Arc::new(|_: &std::path::Path| true));
    manager.insert_client(
        ServerKey {
            name: "mock".into(),
            root: options().root,
        },
        client,
        incoming,
        None,
    );
    let mut docs = Documents::new(manager);
    let path = options().root.join("src/main.rs");

    let mut buf = Buffer::from_text("fn main() {}\n");
    docs.handle(SyncCommand::Open {
        path: path.clone(),
        language: "rust".into(),
        version: buf.version(),
        text: buf.rope().clone(),
    })
    .await;
    let opened = server
        .expect_notification("textDocument/didOpen")
        .await
        .unwrap();
    assert_eq!(opened["textDocument"]["languageId"], "rust");
    assert_eq!(opened["textDocument"]["text"], "fn main() {}\n");

    let before = buf.version();
    let edits = vec![Edit::new(ByteIdx(11), ByteIdx(11), " 1")];
    let changes = ChangeSet::from_edits(edits, buf.rope()).unwrap();
    buf.commit(Transaction::new(changes, None, None, None, TxOrigin::User))
        .unwrap();
    let recorded = buf.changes_since(before).unwrap().cloned().collect();
    docs.handle(SyncCommand::Change {
        path: path.clone(),
        version: buf.version(),
        update: DocUpdate::Incremental(recorded),
    })
    .await;
    let changed = server
        .expect_notification("textDocument/didChange")
        .await
        .unwrap();
    assert_eq!(changed["textDocument"]["version"], 1);
    assert_eq!(
        changed["contentChanges"][0],
        json!({"range": {"start": {"line": 0, "character": 11}, "end": {"line": 0, "character": 11}}, "text": " 1"})
    );

    // Diagnostics for the open file: positions are for the version the
    // server names, or else the last one it was sent.
    let key = ServerKey {
        name: "mock".into(),
        root: options().root,
    };
    let mut params = json!({
        "uri": super::uri::path_to_uri(&path).unwrap().0,
        "diagnostics": [{"range": {"start": {"line": 0, "character": 3}, "end": {"line": 0, "character": 7}},
                         "severity": 2, "message": "m"}]
    });
    let update = docs.diagnostics(&key, Some(params.clone())).unwrap();
    assert_eq!(
        (update.server.as_str(), update.version, update.items.len()),
        ("mock", buf.version(), 1)
    );
    assert_eq!(update.encoding, super::PositionEncoding::Utf8);
    params["version"] = json!(0);
    let update = docs.diagnostics(&key, Some(params.clone())).unwrap();
    assert_eq!(update.version, ruvi_core::tx::BufferVersion(0));
    params["uri"] = json!("file:///elsewhere/other.rs");
    assert!(docs.diagnostics(&key, Some(params)).is_none());

    docs.handle(SyncCommand::Save {
        path: path.clone(),
        text: Rope::from_str("x"),
    })
    .await;
    server.expect_notification("textDocument/didSave").await;
    docs.handle(SyncCommand::Close { path }).await;
    server.expect_notification("textDocument/didClose").await;
}

#[tokio::test]
async fn an_untrusted_root_is_reported_for_the_trust_prompt() {
    use super::manager::{LspManager, ServerDefinition};
    use super::sync::{Documents, SyncCommand};
    use ropey::Rope;
    use ruvi_core::buffer::Buffer;
    use std::sync::Arc;

    let definition = ServerDefinition {
        name: "mock".into(),
        command: ServerCommand {
            program: "mock".into(),
            args: vec![],
        },
        languages: vec!["rust".into()],
        root_markers: vec![],
        initialization_options: None,
        settings: None,
    };
    let (manager, _events) =
        LspManager::new(vec![definition], Arc::new(|_: &std::path::Path| false));
    let mut docs = Documents::new(manager);
    docs.handle(SyncCommand::Open {
        path: std::env::temp_dir().join("trust-prompt/a.rs"),
        language: "rust".into(),
        version: Buffer::from_text("").version(),
        text: Rope::from_str(""),
    })
    .await;
    assert_eq!(docs.untrusted.len(), 1);
    assert_eq!(docs.untrusted[0].name, "mock");
}
