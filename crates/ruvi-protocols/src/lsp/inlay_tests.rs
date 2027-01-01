use lsp_types::{InlayHintLabelPart, Position, Range};

use super::*;

fn hint(label: Label, character: u32, padding: (bool, bool)) -> InlayHint {
    InlayHint {
        position: Position::new(0, character),
        label,
        kind: None,
        text_edits: None,
        tooltip: None,
        padding_left: Some(padding.0),
        padding_right: Some(padding.1),
        data: None,
    }
}

#[test]
fn hints_become_bytes_and_padded_one_line_labels() {
    // Verifies UTF-16 columns map to bytes, parts join and padding is kept.
    let text = Rope::from_str("é(1)\n");
    let parts = Label::InlayHintLabelPartList(vec![
        InlayHintLabelPart {
            value: ": ".into(),
            ..InlayHintLabelPart::default()
        },
        InlayHintLabelPart {
            value: "u8".into(),
            ..InlayHintLabelPart::default()
        },
    ]);
    let found = vec![
        hint(parts, 1, (false, false)),
        hint(Label::String("n:".into()), 2, (false, true)),
    ];
    let out = convert(found, &text, PositionEncoding::Utf16);
    assert_eq!(
        out,
        vec![
            Hint {
                byte: 2,
                text: ": u8".into()
            },
            Hint {
                byte: 3,
                text: "n: ".into()
            },
        ]
    );
}

#[test]
fn hostile_labels_are_cleaned_and_cut() {
    // Verifies control characters never reach the screen and length is bounded.
    let escape = hint(Label::String("\u{1b}\n\t".into()), 0, (true, true));
    assert_eq!(shown(&escape), None);
    let long = hint(Label::String("x".repeat(500)), 0, (false, false));
    assert_eq!(shown(&long).unwrap().chars().count(), MAX_HINT_CHARS + 1);
}

#[test]
fn line_range_clamps_and_respects_position_encoding() {
    let text = Rope::from_str("let a = 1;\nlet é𝄞 = 2;\nlet c = 3;\n");
    // Line 1 is "let é𝄞 = 2;" -> bytes: "let " (4) + "é" (2) + "𝄞" (4) + " = 2;" (5) = 15 bytes.
    // UTF-16 code units: 4 + 1 + 2 + 5 = 12. UTF-32 code points: 4 + 1 + 1 + 5 = 11.
    assert_eq!(
        line_range(&text, &(1..2), PositionEncoding::Utf8),
        Range::new(Position::new(1, 0), Position::new(1, 15))
    );
    assert_eq!(
        line_range(&text, &(1..2), PositionEncoding::Utf16),
        Range::new(Position::new(1, 0), Position::new(1, 12))
    );
    assert_eq!(
        line_range(&text, &(1..2), PositionEncoding::Utf32),
        Range::new(Position::new(1, 0), Position::new(1, 11))
    );

    // Out-of-bounds range clamps cleanly to EOF.
    let clamped = line_range(&text, &(2..999), PositionEncoding::Utf8);
    assert_eq!(
        clamped,
        Range::new(Position::new(2, 0), Position::new(3, 0))
    );

    // Empty range yields an empty LSP range at the clamped start line.
    assert_eq!(
        line_range(&text, &(1..1), PositionEncoding::Utf8),
        Range::new(Position::new(1, 0), Position::new(1, 0))
    );

    // Empty rope yields (0, 0)..(0, 0).
    let empty = Rope::new();
    assert_eq!(
        line_range(&empty, &(0..10), PositionEncoding::Utf16),
        Range::new(Position::new(0, 0), Position::new(0, 0))
    );
}

const SLOW_INLAY_SERVER: &str = r#"
import json, sys, time
log_path = sys.argv[1]
def read():
    n = 0
    while True:
        line = sys.stdin.buffer.readline()
        if not line:
            return None
        if line in (b"\r\n", b"\n"):
            break
        if line.lower().startswith(b"content-length:"):
            n = int(line.split(b":")[1])
    return json.loads(sys.stdin.buffer.read(n))
def send(m):
    b = json.dumps(m).encode()
    sys.stdout.buffer.write(b"Content-Length: %d\r\n\r\n" % len(b) + b)
    sys.stdout.buffer.flush()
while True:
    m = read()
    if m is None or m.get("method") == "exit":
        break
    if m.get("method") == "initialize":
        time.sleep(0.25)
        send({"jsonrpc": "2.0", "id": m["id"], "result": {"capabilities": {
            "positionEncoding": "utf-8",
            "textDocumentSync": {"openClose": True, "change": 2},
            "inlayHintProvider": True}}})
    elif m.get("method") == "textDocument/inlayHint":
        r = m["params"]["range"]
        with open(log_path, "a") as f:
            f.write("%d..%d\n" % (r["start"]["line"], r["end"]["line"]))
        send({"jsonrpc": "2.0", "id": m["id"], "result": [
            {"position": {"line": r["start"]["line"], "character": 0}, "label": ": ok"}]})
    elif m.get("method") == "shutdown":
        send({"jsonrpc": "2.0", "id": m["id"], "result": None})
"#;

#[test]
fn queued_inlay_hints_ask_each_range_once_during_server_startup() {
    use std::path::Path;
    use std::time::{Duration, Instant};

    use super::super::ServerCommand;
    use super::super::manager::ServerDefinition;
    use super::super::sync::{Setup, SyncCommand, SyncHandle, SyncNotice};

    let Some(python) = ["/usr/bin/python3", "/usr/local/bin/python3", "/bin/python3"]
        .iter()
        .map(PathBuf::from)
        .find(|p| p.exists())
    else {
        return;
    };

    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("slow_inlay.py");
    let log_file = dir.path().join("requests.log");
    std::fs::write(&script, SLOW_INLAY_SERVER).unwrap();

    let log_arg = log_file.display().to_string();
    let setup: Setup = Box::new(move || {
        (
            vec![ServerDefinition {
                name: "slow_inlay".into(),
                command: ServerCommand {
                    program: python,
                    args: vec!["-I".into(), script.display().to_string(), log_arg],
                },
                languages: vec!["rust".into()],
                root_markers: vec![],
                initialization_options: None,
                settings: None,
            }],
            Arc::new(|_: &Path| true),
        )
    });

    let handle = SyncHandle::spawn(setup).unwrap();
    let file = dir.path().join("main.rs");
    let text = Rope::from_str(&"let x = 1;\n".repeat(200));
    let version = BufferVersion(1);
    handle.send(SyncCommand::Open {
        path: file.clone(),
        language: "rust".into(),
        version,
        text: text.clone(),
    });

    // Queue multiple inlay hint requests while the server is still initializing.
    for start in [0usize, 40, 0, 40] {
        handle.send(SyncCommand::InlayHints(LinesRequest {
            path: file.clone(),
            version,
            text: text.clone(),
            lines: start..(start + 15),
        }));
    }

    let deadline = Instant::now() + Duration::from_secs(10);
    let mut answered = Vec::new();
    while answered.len() < 2 {
        if let Some(SyncNotice::InlayHints(reply)) = handle.try_notice() {
            assert!(reply.hints.as_ref().is_some_and(|h| !h.is_empty()));
            answered.push((reply.lines.start, reply.lines.end));
        }
        assert!(Instant::now() < deadline, "no inlay hint reply in 10 s");
        std::thread::sleep(Duration::from_millis(10));
    }
    answered.sort_unstable();
    assert_eq!(answered, [(0, 15), (40, 55)]);

    // Give a brief moment to ensure no extra duplicate requests were spawned.
    std::thread::sleep(Duration::from_millis(50));
    assert!(handle.try_notice().is_none(), "expected one reply a range");
    let logged = std::fs::read_to_string(&log_file).unwrap();
    let mut lines: Vec<&str> = logged.lines().collect();
    lines.sort_unstable();
    assert_eq!(
        lines,
        ["0..14", "40..54"],
        "one request for each queued range"
    );
    handle.shutdown();
}
