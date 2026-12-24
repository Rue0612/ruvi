//! Framing round trips and strict header limits for sync I/O.

use std::io::BufReader;

use serde_json::json;

use super::*;

#[test]
fn round_trip_keeps_the_message() {
    let message = json!({ "jsonrpc": "2.0", "id": 1, "method": "ui/open" });
    let mut bytes = Vec::new();
    write_message(&mut bytes, &message).unwrap();
    let mut reader = BufReader::new(bytes.as_slice());
    assert_eq!(read_message(&mut reader).unwrap(), Some(message));
    assert_eq!(
        read_message(&mut reader).unwrap(),
        None,
        "end of input is a clean stop"
    );
}

#[test]
fn header_name_is_case_insensitive_and_other_headers_are_skipped() {
    let input = b"content-length: 2\r\nContent-Type: x\r\n\r\n{}";
    let mut reader = BufReader::new(&input[..]);
    assert_eq!(read_message(&mut reader).unwrap(), Some(json!({})));
}

#[test]
fn multibyte_utf8_other_header_does_not_panic() {
    let input = "éééééééééé: x\r\nContent-Length: 2\r\n\r\n{}";
    let mut reader = BufReader::new(input.as_bytes());
    assert_eq!(read_message(&mut reader).unwrap(), Some(json!({})));
}

#[test]
fn oversized_message_is_refused_before_reading_it() {
    let input = format!("Content-Length: {}\r\n\r\n", MAX_MESSAGE_LEN + 1);
    let mut reader = BufReader::new(input.as_bytes());
    let err = read_message(&mut reader).unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::InvalidData);
}

#[test]
fn input_ending_inside_a_header_is_an_error() {
    for raw in [&b"Content-Length: 5\r\n"[..], &b"Content-Length: 5"[..]] {
        let mut reader = BufReader::new(raw);
        let err = read_message(&mut reader).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
    }
}

#[test]
fn oversized_header_line_is_rejected_and_exact_limit_is_accepted() {
    let exact_pad = "a".repeat(MAX_HEADER_LINE_LEN - 9);
    let exact_input = format!("X-Pad: {exact_pad}\r\nContent-Length: 2\r\n\r\n{{}}");
    let mut exact_reader = BufReader::new(exact_input.as_bytes());
    assert_eq!(read_message(&mut exact_reader).unwrap(), Some(json!({})));

    let over_pad = "a".repeat(MAX_HEADER_LINE_LEN - 8);
    let over_input = format!("X-Pad: {over_pad}\r\nContent-Length: 2\r\n\r\n{{}}");
    let mut over_reader = BufReader::new(over_input.as_bytes());
    let err = read_message(&mut over_reader).unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::InvalidData);

    let unterminated = "a".repeat(MAX_HEADER_LINE_LEN + 16);
    let mut unterminated_reader = BufReader::new(unterminated.as_bytes());
    let err = read_message(&mut unterminated_reader).unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::InvalidData);
}

#[test]
fn too_many_header_lines_are_rejected_and_exact_limit_is_accepted() {
    let mut exact = String::new();
    for _ in 0..(MAX_HEADER_LINES - 1) {
        exact.push_str("X-Other: 1\r\n");
    }
    exact.push_str("Content-Length: 2\r\n\r\n{}");
    let mut exact_reader = BufReader::new(exact.as_bytes());
    assert_eq!(read_message(&mut exact_reader).unwrap(), Some(json!({})));

    let mut over = String::new();
    for _ in 0..MAX_HEADER_LINES {
        over.push_str("X-Other: 1\r\n");
    }
    over.push_str("Content-Length: 2\r\n\r\n{}");
    let mut over_reader = BufReader::new(over.as_bytes());
    let err = read_message(&mut over_reader).unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::InvalidData);
}

#[test]
fn non_digit_content_length_is_rejected() {
    for raw in [
        "Content-Length: +42\r\n\r\n{}",
        "Content-Length: +2\r\n\r\n{}",
        "Content-Length: \r\n\r\n{}",
        "Content-Length: -1\r\n\r\n{}",
        "Content-Length: 2a\r\n\r\n{}",
    ] {
        let mut reader = BufReader::new(raw.as_bytes());
        let err = read_message(&mut reader).unwrap_err();
        assert_eq!(
            err.kind(),
            io::ErrorKind::InvalidData,
            "expected InvalidData for {raw:?}"
        );
    }
}

#[test]
fn duplicate_and_conflicting_content_length_headers_are_rejected() {
    for raw in [
        &b"Content-Length: 2\r\nContent-Length: 2\r\n\r\n{}"[..],
        &b"Content-Length: 2\r\nContent-Length: 5\r\n\r\n{}"[..],
        &b"Content-Length: 2\r\ncontent-length: 2\r\n\r\n{}"[..],
    ] {
        let mut reader = BufReader::new(raw);
        let err = read_message(&mut reader).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
    }
}

#[test]
fn missing_content_length_blank_leading_line_and_malformed_headers_are_rejected() {
    for raw in [
        &b"Content-Type: x\r\n\r\n{}"[..],
        &b"\r\n"[..],
        &b"\r\nContent-Length: 2\r\n\r\n{}"[..],
        &b"NotAHeader\r\nContent-Length: 2\r\n\r\n{}"[..],
        &b"\xff: x\r\nContent-Length: 2\r\n\r\n{}"[..],
    ] {
        let mut reader = BufReader::new(raw);
        let err = read_message(&mut reader).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
    }
}
