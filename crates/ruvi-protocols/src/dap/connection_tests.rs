//! [`Connection`] against a scripted adapter on in-memory pipes.

use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{DuplexStream, ReadHalf, WriteHalf};

use super::connection::{Connection, EventReceiver, RequestError};
use crate::codec::{FrameReader, FrameWriter};
use crate::lsp::mailbox::DROPPABLE_CAP;

const PIPE_BYTES: usize = 64;
const PATIENCE: Duration = Duration::from_secs(5);

/// The adapter's end of the stream.
struct Adapter {
    reader: FrameReader<ReadHalf<DuplexStream>>,
    writer: FrameWriter<WriteHalf<DuplexStream>>,
}

impl Adapter {
    async fn receive(&mut self) -> Value {
        let frame = tokio::time::timeout(PATIENCE, self.reader.read_frame())
            .await
            .expect("the client sent nothing")
            .unwrap()
            .expect("the client closed the stream");
        serde_json::from_slice(&frame).unwrap()
    }

    async fn send(&mut self, message: Value) {
        self.send_bytes(&serde_json::to_vec(&message).unwrap())
            .await;
    }

    async fn send_bytes(&mut self, frame: &[u8]) {
        self.writer.write_frame(frame).await.unwrap();
    }

    async fn event(&mut self, name: &str, body: Value) {
        self.send(json!({"seq": 0, "type": "event", "event": name, "body": body}))
            .await;
    }
}

fn connect() -> (Connection, EventReceiver, Adapter) {
    let (ours, theirs) = tokio::io::duplex(PIPE_BYTES);
    let (reader, writer) = tokio::io::split(ours);
    let (connection, events) = Connection::start(reader, writer);
    let (reader, writer) = tokio::io::split(theirs);
    let adapter = Adapter {
        reader: FrameReader::new(reader),
        writer: FrameWriter::new(writer),
    };
    (connection, events, adapter)
}

fn success(request_seq: i64, body: &Value) -> Value {
    json!({"seq": 0, "type": "response", "request_seq": request_seq, "success": true, "body": body})
}

fn failure(request_seq: i64, message: &str) -> Value {
    json!({
        "seq": 0, "type": "response", "request_seq": request_seq,
        "success": false, "message": message
    })
}

#[tokio::test]
async fn a_start_goes_on_while_launch_waits_for_its_answer() {
    let (connection, mut events, mut adapter) = connect();
    let launch = connection
        .request("launch", Some(&json!({"program": "/app"})))
        .unwrap();
    assert_eq!(adapter.receive().await["command"], "launch");
    adapter.event("initialized", Value::Null).await;
    assert_eq!(events.recv().await.unwrap().name, "initialized");

    let done = connection.request::<()>("configurationDone", None).unwrap();
    assert_eq!(adapter.receive().await["seq"], 2);
    adapter.send(success(2, &Value::Null)).await;
    adapter.send(success(1, &json!({"ok": true}))).await;

    assert_eq!(done.wait().await, Ok(Value::Null));
    assert_eq!(launch.wait().await, Ok(json!({"ok": true})));
}

#[tokio::test]
async fn requests_go_out_in_the_order_they_were_made() {
    let (connection, _events, mut adapter) = connect();
    let pending: Vec<_> = (0..20)
        .map(|n| connection.request("next", Some(&n)).unwrap())
        .collect();
    for n in 0..20 {
        let request = adapter.receive().await;
        assert_eq!(request["seq"], n + 1);
        assert_eq!(request["arguments"], n);
    }
    drop(pending);
}

#[tokio::test]
async fn failures_say_whether_the_request_was_cancelled() {
    let (connection, _events, mut adapter) = connect();
    for (message, expected) in [
        ("cancelled", RequestError::Cancelled),
        ("canceled", RequestError::Cancelled),
        ("no such file", RequestError::Refused("no such file".into())),
    ] {
        let pending = connection.request::<()>("variables", None).unwrap();
        let seq = adapter.receive().await["seq"].as_i64().unwrap();
        adapter.send(failure(seq, message)).await;
        assert_eq!(pending.wait().await, Err(expected));
    }
}

#[tokio::test]
async fn an_adapter_may_not_run_programs_through_ruvi() {
    let (connection, _events, mut adapter) = connect();
    for command in ["runInTerminal", "startDebugging"] {
        adapter
            .send(json!({
                "seq": 40, "type": "request", "command": command,
                "arguments": {"cwd": "/", "args": ["sh"]}
            }))
            .await;
        let answer = adapter.receive().await;
        assert_eq!(answer["type"], "response");
        assert_eq!(answer["request_seq"], 40);
        assert_eq!(answer["success"], false);
        assert_eq!(answer["command"], command);
    }
    assert!(!connection.is_closed());
}

#[tokio::test]
async fn a_bad_message_or_an_unknown_answer_is_skipped() {
    let (connection, _events, mut adapter) = connect();
    let pending = connection.request::<()>("threads", None).unwrap();
    adapter.receive().await;
    adapter.send_bytes(b"{not json").await;
    adapter.send(json!({"type": "surprise"})).await;
    adapter.send(success(99, &Value::Null)).await;
    adapter.send(success(1, &json!(1))).await;
    assert_eq!(pending.wait().await, Ok(json!(1)));
}

#[tokio::test]
async fn an_ignored_answer_leaves_nothing_behind() {
    let (connection, _events, mut adapter) = connect();
    drop(connection.request::<()>("threads", None).unwrap());
    adapter.receive().await;
    adapter.send(success(1, &json!("late"))).await;

    let pending = connection.request::<()>("threads", None).unwrap();
    adapter.receive().await;
    adapter.send(success(2, &json!("mine"))).await;
    assert_eq!(pending.wait().await, Ok(json!("mine")));
}

#[tokio::test]
async fn an_adapter_that_exits_fails_waiting_requests_and_ends_the_events() {
    let (connection, mut events, mut adapter) = connect();
    let pending = connection.request::<()>("threads", None).unwrap();
    adapter.receive().await;
    adapter.event("terminated", Value::Null).await;
    drop(adapter);

    let result = tokio::time::timeout(PATIENCE, pending.wait()).await;
    assert_eq!(result.expect("must not hang"), Err(RequestError::Closed));
    assert_eq!(events.recv().await.unwrap().name, "terminated");
    assert_eq!(events.recv().await, None);
    assert!(connection.is_closed());
    assert_eq!(
        connection.request::<()>("next", None).unwrap_err(),
        RequestError::Closed
    );
}

#[tokio::test]
async fn dropping_the_connection_ends_the_adapters_input_after_what_was_sent() {
    let (connection, _events, mut adapter) = connect();
    let pending = connection.request::<()>("disconnect", None).unwrap();
    drop(connection);
    assert_eq!(pending.wait().await, Err(RequestError::Closed));
    assert_eq!(adapter.receive().await["command"], "disconnect");
}

#[tokio::test]
async fn a_flood_of_output_never_pushes_out_a_stop() {
    let (connection, mut events, mut adapter) = connect();
    let flood = 2 * DROPPABLE_CAP;
    adapter.event("stopped", json!({"threadId": 1})).await;
    for n in 0..flood {
        adapter.event("output", json!({"output": n})).await;
    }
    // Reading starts only after the answer, so the flood really waits.
    let pending = connection.request::<()>("threads", None).unwrap();
    adapter.receive().await;
    adapter.send(success(1, &Value::Null)).await;
    pending.wait().await.unwrap();

    let received: Vec<_> = std::iter::from_fn(|| events.try_recv()).collect();
    assert_eq!(received[0].name, "stopped");
    assert_eq!(received.len(), 1 + DROPPABLE_CAP);
    assert_eq!(received.last().unwrap().body, json!({"output": flood - 1}));
}

#[tokio::test]
async fn a_logpoint_in_a_loop_keeps_only_the_newest_state() {
    let (connection, mut events, mut adapter) = connect();
    adapter.event("stopped", json!({"threadId": 1})).await;
    for hits in 0..100 {
        adapter
            .event("breakpoint", json!({"breakpoint": {"id": 1, "hits": hits}}))
            .await;
        adapter.event("continued", json!({"threadId": 1})).await;
    }
    adapter
        .event("breakpoint", json!({"breakpoint": {"id": 2}}))
        .await;
    adapter.event("terminated", Value::Null).await;
    // The answer comes after the events, so they all wait by now.
    let pending = connection.request::<()>("threads", None).unwrap();
    adapter.receive().await;
    adapter.send(success(1, &Value::Null)).await;
    pending.wait().await.unwrap();

    let received: Vec<_> = std::iter::from_fn(|| events.try_recv()).collect();
    let names: Vec<_> = received.iter().map(|event| event.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "stopped",
            "breakpoint",
            "continued",
            "breakpoint",
            "terminated"
        ]
    );
    assert_eq!(received[1].body["breakpoint"]["hits"], 99);
}
