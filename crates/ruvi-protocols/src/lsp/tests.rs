//! Tests against a scripted in-memory language server.

use std::path::PathBuf;
use std::str::FromStr;
use std::time::Duration;

use lsp_types::request::HoverRequest;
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
struct MockServer {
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
async fn connect(
    capabilities: Value,
) -> (
    LspClient,
    tokio::sync::mpsc::UnboundedReceiver<Incoming>,
    MockServer,
    Value,
) {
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
    Uri::from_str("file:///work/proj/src/main.rs").unwrap()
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
        lsp_types::HoverContents::Markup(ref m) if m.value == "`fn main()`"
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
                vec![lsp_types::TextDocumentContentChangeEvent {
                    range: None,
                    range_length: None,
                    text: "fn main() { }\n".into(),
                }],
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
async fn server_requests_and_notifications_reach_the_incoming_channel() {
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

    client.respond(req.id, Ok(json!([]))).unwrap();
    assert_eq!(
        server.recv().await,
        Message::response_ok(RequestId::String("cfg-1".into()), json!([]))
    );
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
    let err = LspClient::spawn(&command, opts).await.unwrap_err();
    assert!(matches!(err, StartError::Spawn { .. }), "{err}");

    let err = LspClient::spawn(
        &command,
        ClientOptions {
            root: PathBuf::from("relative"),
            ..options()
        },
    )
    .await
    .unwrap_err();
    assert!(matches!(err, StartError::BadRoot(_)), "{err}");
}
