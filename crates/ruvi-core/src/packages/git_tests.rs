use std::time::Duration;

use super::super::GitSource;
use super::*;

const ROOMY: Limits = Limits {
    total_bytes: 64 * BYTES_PER_MIB,
    entries: 1000,
    file_bytes: 64 * BYTES_PER_MIB,
    time: Duration::from_secs(60),
};

/// A repository whose one commit holds what `script` made, fetched into a new
/// directory under `limits`.
fn fetch(script: &str, limits: &Limits) -> Result<(), PackageError> {
    let tmp = tempfile::tempdir().unwrap();
    let origin = tmp.path().join("origin");
    std::fs::create_dir(&origin).unwrap();
    let setup = format!(
        "git init -q && {script} && git add -A && \
         git -c user.name=t -c user.email=t@example.com -c commit.gpgsign=false commit -qm c"
    );
    let made = Command::new("sh")
        .args(["-c", &setup])
        .current_dir(&origin)
        .status()
        .unwrap();
    assert!(made.success());
    let url = origin.to_str().unwrap().to_owned();
    let rev = git(&origin, &url, &["rev-parse", "HEAD"]).unwrap();
    let source = GitSource {
        url,
        rev,
        tag: None,
    };
    source.fetch_within(&tmp.path().join("dest"), limits)
}

#[test]
fn a_repository_within_the_limits_is_fetched() {
    fetch("mkdir d && echo x > d/f", &ROOMY).unwrap();
}

/// Random bytes, so the pack is as large as the file.
#[test]
fn a_download_over_the_file_limit_fails() {
    let limits = Limits {
        file_bytes: BYTES_PER_MIB,
        ..ROOMY
    };
    let err = fetch("head -c 3000000 /dev/urandom > f", &limits).unwrap_err();
    assert!(err.to_string().contains("larger than 1 MiB"), "{err}");
}

/// Zeros, so the pack is tiny and only the checkout is large.
#[test]
fn a_checkout_over_the_total_limit_fails() {
    let limits = Limits {
        total_bytes: 2 * BYTES_PER_MIB,
        ..ROOMY
    };
    let err = fetch("head -c 9000000 /dev/zero > f", &limits).unwrap_err();
    assert!(err.to_string().contains("more than 2 MiB"), "{err}");
}

#[test]
fn a_checkout_with_too_many_files_fails() {
    let limits = Limits {
        entries: 200,
        ..ROOMY
    };
    let script = "for i in $(seq 300); do echo $i > $i; done";
    let err = fetch(script, &limits).unwrap_err();
    assert!(err.to_string().contains("more than 200 files"), "{err}");
}
