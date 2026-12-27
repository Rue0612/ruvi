//! Unit tests for newline-delimited JSON-RPC 2.0 framing and envelopes.

use std::io::Cursor;

use super::*;

#[test]
fn exact_limit_with_newline() {
    let mut bytes_reader = Cursor::new(b"12345\n");
    let mut buf = b"stale".to_vec();
    assert_eq!(
        read_bounded_bytes(&mut bytes_reader, &mut buf, 5).unwrap(),
        BoundedLine::Line(b"12345\n".as_slice())
    );
    assert_eq!(
        read_bounded_bytes(&mut bytes_reader, &mut buf, 5).unwrap(),
        BoundedLine::Eof
    );

    let mut str_reader = Cursor::new(b"12345\n");
    assert_eq!(
        read_bounded_line(&mut str_reader, 5).unwrap(),
        BoundedLine::Line("12345".to_owned())
    );
    assert_eq!(
        read_bounded_line(&mut str_reader, 5).unwrap(),
        BoundedLine::Eof
    );
}

#[test]
fn exact_limit_at_eof_without_newline() {
    let mut bytes_reader = Cursor::new(b"12345");
    let mut buf = Vec::new();
    assert_eq!(
        read_bounded_bytes(&mut bytes_reader, &mut buf, 5).unwrap(),
        BoundedLine::Line(b"12345".as_slice())
    );
    assert_eq!(
        read_bounded_bytes(&mut bytes_reader, &mut buf, 5).unwrap(),
        BoundedLine::Eof
    );

    let mut str_reader = Cursor::new(b"12345");
    assert_eq!(
        read_bounded_line(&mut str_reader, 5).unwrap(),
        BoundedLine::Line("12345".to_owned())
    );
    assert_eq!(
        read_bounded_line(&mut str_reader, 5).unwrap(),
        BoundedLine::Eof
    );
}

#[test]
fn one_byte_over_limit_with_and_without_newline() {
    let mut buf = Vec::new();
    let mut with_nl = Cursor::new(b"123456\n");
    assert_eq!(
        read_bounded_bytes(&mut with_nl, &mut buf, 5).unwrap(),
        BoundedLine::TooLong
    );
    assert!(buf.len() <= 7);

    let mut without_nl = Cursor::new(b"123456");
    assert_eq!(
        read_bounded_bytes(&mut without_nl, &mut buf, 5).unwrap(),
        BoundedLine::TooLong
    );
    assert!(buf.len() <= 7);

    let mut str_with_nl = Cursor::new(b"123456\n");
    assert_eq!(
        read_bounded_line(&mut str_with_nl, 5).unwrap(),
        BoundedLine::TooLong
    );

    let mut str_without_nl = Cursor::new(b"123456");
    assert_eq!(
        read_bounded_line(&mut str_without_nl, 5).unwrap(),
        BoundedLine::TooLong
    );
}

#[test]
fn unbounded_input_buffers_at_most_max_plus_two() {
    let mut huge = Cursor::new(vec![b'a'; 1024]);
    let mut buf = Vec::new();
    assert_eq!(
        read_bounded_bytes(&mut huge, &mut buf, 5).unwrap(),
        BoundedLine::TooLong
    );
    assert_eq!(buf.len(), 7);
}

#[test]
fn empty_eof_and_empty_line() {
    let mut empty = Cursor::new(b"");
    let mut buf = b"prior".to_vec();
    assert_eq!(
        read_bounded_bytes(&mut empty, &mut buf, 5).unwrap(),
        BoundedLine::Eof
    );
    assert_eq!(buf, b"");

    let mut empty_str = Cursor::new(b"");
    assert_eq!(
        read_bounded_line(&mut empty_str, 5).unwrap(),
        BoundedLine::Eof
    );

    let mut nl = Cursor::new(b"\n");
    assert_eq!(
        read_bounded_bytes(&mut nl, &mut buf, 0).unwrap(),
        BoundedLine::Line(b"\n".as_slice())
    );

    let mut nl_str = Cursor::new(b"\n");
    assert_eq!(
        read_bounded_line(&mut nl_str, 0).unwrap(),
        BoundedLine::Line(String::new())
    );
}

#[test]
fn invalid_utf8_preserved_in_bytes_and_rejected_in_line() {
    let mut bytes_reader = Cursor::new(b"\xff\xfe\n");
    let mut buf = Vec::new();
    assert_eq!(
        read_bounded_bytes(&mut bytes_reader, &mut buf, 5).unwrap(),
        BoundedLine::Line(b"\xff\xfe\n".as_slice())
    );

    let mut str_reader = Cursor::new(b"\xff\xfe\n");
    let err = read_bounded_line(&mut str_reader, 5).unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::InvalidData);
}

#[test]
fn buffer_reuse_across_multiple_lines() {
    let mut reader = Cursor::new(b"first\nsecond\n");
    let mut buf = Vec::new();
    assert_eq!(
        read_bounded_bytes(&mut reader, &mut buf, 6).unwrap(),
        BoundedLine::Line(b"first\n".as_slice())
    );
    assert_eq!(
        read_bounded_bytes(&mut reader, &mut buf, 6).unwrap(),
        BoundedLine::Line(b"second\n".as_slice())
    );
    assert_eq!(
        read_bounded_bytes(&mut reader, &mut buf, 6).unwrap(),
        BoundedLine::Eof
    );
}

#[test]
fn write_line_and_envelopes_round_trip() {
    let req = request(&json!(1), "ping", &json!({}));
    assert_eq!(req["jsonrpc"], JSONRPC_VERSION);
    assert_eq!(req["id"], 1);
    assert_eq!(req["method"], "ping");

    let notif = notification("notifications/initialized", &json!({}));
    assert_eq!(notif["jsonrpc"], JSONRPC_VERSION);
    assert!(notif.get("id").is_none());
    assert_eq!(notif["method"], "notifications/initialized");

    let ok = result_response(&json!(2), Ok(json!({ "ok": true })));
    assert_eq!(ok, response(&json!(2), &json!({ "ok": true })));

    let err = result_response(&json!(3), Err((INVALID_PARAMS, "bad".to_owned())));
    assert_eq!(err, error_response(&json!(3), INVALID_PARAMS, "bad"));

    let mut out = Vec::new();
    write_line(&mut out, &ok).unwrap();
    assert!(out.ends_with(b"\n"));
    let parsed: Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(parsed, ok);
}
