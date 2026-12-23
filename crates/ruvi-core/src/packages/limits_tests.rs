use super::*;

const SMALL: Limits = Limits {
    total_bytes: 2 * BYTES_PER_MIB,
    entries: 20,
    file_bytes: BYTES_PER_MIB,
    time: Duration::from_secs(30),
};

/// Runs `script` in an empty directory under `limits`.
fn run_script(script: &str, limits: &Limits) -> Result<Output, String> {
    let dir = tempfile::tempdir().unwrap();
    let mut command = Command::new("sh");
    command.args(["-c", script]).current_dir(dir.path());
    run(&mut command, "sh", dir.path(), limits)
}

#[test]
fn a_tool_within_the_limits_keeps_its_output_and_status() {
    let output = run_script("mkdir d; echo x > d/f; echo out; echo err >&2", &SMALL).unwrap();
    assert!(output.status.success());
    assert_eq!(output.stdout, b"out\n");
    assert_eq!(output.stderr, b"err\n");
    assert!(!run_script("exit 3", &SMALL).unwrap().status.success());
}

/// Without a limit these scripts would never end.
#[test]
fn a_tool_that_keeps_writing_is_stopped() {
    let err = run_script("while :; do head -c 65536 /dev/zero >> f; done", &SMALL).unwrap_err();
    assert!(err.contains("more than 2 MiB"), "{err}");
    let err = run_script("i=0; while :; do mkdir -p d/$i; i=$((i+1)); done", &SMALL).unwrap_err();
    assert!(err.contains("more than 20 files"), "{err}");
}

#[test]
fn a_tool_that_finished_past_a_limit_fails_too() {
    let err = run_script("head -c 3000000 /dev/zero > f", &SMALL).unwrap_err();
    assert!(err.contains("more than 2 MiB"), "{err}");
}

/// The archive is a few KB; its one file is 3 MB.
#[test]
fn a_zip_over_the_limit_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let made = Command::new("sh")
        .args([
            "-c",
            "head -c 3000000 /dev/zero > f && zip -q a.zip f && mkdir out",
        ])
        .current_dir(dir.path())
        .status()
        .unwrap();
    if !made.success() {
        return; // `zip` is not installed.
    }
    let (archive, out) = (dir.path().join("a.zip"), dir.path().join("out"));
    let args = [
        OsStr::new("-q"),
        archive.as_os_str(),
        OsStr::new("-d"),
        out.as_os_str(),
    ];
    let err = unpack("unzip", &args, &out, &SMALL).unwrap_err();
    assert!(err.contains("more than 2 MiB"), "{err}");
}

#[test]
fn a_tool_that_hangs_is_stopped() {
    let limits = Limits {
        time: Duration::from_millis(50),
        ..SMALL
    };
    let err = run_script("exec sleep 60", &limits).unwrap_err();
    assert!(err.contains("took too long"), "{err}");
}

#[test]
fn a_tool_that_prints_without_end_is_stopped() {
    let err = run_script("exec yes", &SMALL).unwrap_err();
    assert!(err.contains("printed too much"), "{err}");
}

/// A link may point at a large directory; it counts as one entry.
#[test]
fn links_are_not_followed() {
    assert!(run_script("ln -s / root", &SMALL).is_ok());
}
