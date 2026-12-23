use super::*;

/// A program that never stops printing cannot fill the disk.
#[test]
fn output_past_the_limit_stops_the_program_and_leaves_no_file() {
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("out");
    let err = run_capped("yes", &[], &dest, BYTES_PER_MIB).unwrap_err();
    assert!(err.contains("larger than 1 MiB"), "{err}");
    assert!(!dest.exists());
}

#[test]
fn output_up_to_the_limit_is_kept_whole() {
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("out");
    let args = ["-c", "1024", "/dev/zero"].map(OsStr::new);
    run_capped("head", &args, &dest, 1024).unwrap();
    assert_eq!(std::fs::metadata(&dest).unwrap().len(), 1024);
    assert!(run_capped("head", &args, &dest, 1023).is_err());
}

#[test]
fn a_failing_program_reports_its_own_error() {
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("out");
    let missing = dir.path().join("missing");
    let err = run_to_file("cat", &[missing.as_os_str()], &dest).unwrap_err();
    assert!(err.starts_with("cat failed: "), "{err}");
    let err = run_to_file("no-such-program-ruvi", &[], &dest).unwrap_err();
    assert!(err.contains("is not installed"), "{err}");
}
