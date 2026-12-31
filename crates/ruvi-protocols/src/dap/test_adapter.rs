//! The scripted adapter that the tests talk to, on in-memory pipes.

use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{DuplexStream, ReadHalf, WriteHalf};

use crate::codec::{FrameReader, FrameWriter};

const PIPE_BYTES: usize = 64;
pub(super) const PATIENCE: Duration = Duration::from_secs(5);

/// The adapter's end of the stream.
pub(super) struct Adapter {
    reader: FrameReader<ReadHalf<DuplexStream>>,
    writer: FrameWriter<WriteHalf<DuplexStream>>,
}

impl Adapter {
    pub(super) async fn receive(&mut self) -> Value {
        let frame = tokio::time::timeout(PATIENCE, self.reader.read_frame())
            .await
            .expect("the client sent nothing")
            .unwrap()
            .expect("the client closed the stream");
        serde_json::from_slice(&frame).unwrap()
    }

    pub(super) async fn send(&mut self, message: Value) {
        self.send_bytes(&serde_json::to_vec(&message).unwrap())
            .await;
    }

    pub(super) async fn send_bytes(&mut self, frame: &[u8]) {
        self.writer.write_frame(frame).await.unwrap();
    }

    pub(super) async fn event(&mut self, name: &str, body: Value) {
        self.send(json!({"seq": 0, "type": "event", "event": name, "body": body}))
            .await;
    }

    /// Receives `command`, answers it, and returns its arguments.
    pub(super) async fn answer(&mut self, command: &str, body: Value) -> Value {
        let mut request = self.receive().await;
        assert_eq!(request["command"], command);
        self.send(success(request["seq"].as_i64().unwrap(), &body))
            .await;
        request["arguments"].take()
    }
}

/// The client's two halves of a stream, and the adapter at its other end.
pub(super) fn pipes() -> (ReadHalf<DuplexStream>, WriteHalf<DuplexStream>, Adapter) {
    let (ours, theirs) = tokio::io::duplex(PIPE_BYTES);
    let (reader, writer) = tokio::io::split(ours);
    let (their_reader, their_writer) = tokio::io::split(theirs);
    let adapter = Adapter {
        reader: FrameReader::new(their_reader),
        writer: FrameWriter::new(their_writer),
    };
    (reader, writer, adapter)
}

pub(super) fn success(request_seq: i64, body: &Value) -> Value {
    json!({"seq": 0, "type": "response", "request_seq": request_seq, "success": true, "body": body})
}

pub(super) fn failure(request_seq: i64, message: &str) -> Value {
    json!({
        "seq": 0, "type": "response", "request_seq": request_seq,
        "success": false, "message": message
    })
}
