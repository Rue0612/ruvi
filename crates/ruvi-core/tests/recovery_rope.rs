#![forbid(unsafe_code)]
//! A recovery copy is written straight from the buffer's [`Rope`].

use std::fs;

use ropey::Rope;
use ruvi_core::persistence::{
    RecoveryRecord, RopeText, read_recovery_record, write_recovery_record,
};
use tempfile::tempdir;

fn record<T>(content: T) -> RecoveryRecord<T> {
    RecoveryRecord {
        target_path: "main.rs".into(),
        pid: 1,
        hostname: "host".to_owned(),
        timestamp_unix_secs: 1_700_000_000,
        base_sha256: [1u8; 32],
        modified: true,
        content,
        cursor_char: 4,
    }
}

#[test]
fn a_copy_written_from_a_rope_is_the_same_as_one_written_from_a_string() {
    let dir = tempdir().unwrap();
    let text = "fn main() {} // ação 漢字\n".repeat(20_000);
    let rope = Rope::from_str(&text);
    assert!(rope.chunks().count() > 1, "the text spans several chunks");
    let (string_copy, rope_copy) = (dir.path().join("a.swp"), dir.path().join("b.swp"));

    write_recovery_record(&string_copy, &record(text.clone())).unwrap();
    write_recovery_record(&rope_copy, &record(RopeText(rope))).unwrap();

    assert_eq!(
        fs::read(&rope_copy).unwrap(),
        fs::read(&string_copy).unwrap()
    );
    assert_eq!(read_recovery_record(&rope_copy).unwrap().0.content, text);
}
