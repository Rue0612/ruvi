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

#[test]
fn transient_fetch_failures_are_retried_until_success() {
    let mut attempts = 0;
    let value = retry_with_backoff(FETCH_ATTEMPTS, Duration::ZERO, || {
        attempts += 1;
        if attempts < 3 {
            Err(PackageError::Git {
                url: "https://example.invalid/repo".into(),
                message: "fatal: unable to access: Connection reset by peer".into(),
            })
        } else {
            Ok("fetched")
        }
    })
    .unwrap();
    assert_eq!(value, "fetched");
    assert_eq!(attempts, 3);
}

#[test]
fn transient_fetch_failures_stop_after_max_attempts() {
    let mut attempts = 0;
    let err = retry_with_backoff(FETCH_ATTEMPTS, Duration::ZERO, || -> Result<(), _> {
        attempts += 1;
        Err(PackageError::Git {
            url: "https://example.invalid/repo".into(),
            message: "fatal: HTTP 503".into(),
        })
    })
    .unwrap_err();
    assert_eq!(attempts, FETCH_ATTEMPTS);
    assert!(err.to_string().contains("HTTP 503"), "{err}");
}

#[test]
fn size_limit_and_rev_mismatch_errors_are_not_retried() {
    let tmp = tempfile::tempdir().unwrap();
    let origin = tmp.path().join("origin");
    std::fs::create_dir(&origin).unwrap();
    let setup = "git init -q && head -c 3000000 /dev/urandom > f && git add -A && \
                 git -c user.name=t -c user.email=t@example.com -c commit.gpgsign=false commit -qm c";
    assert!(
        Command::new("sh")
            .args(["-c", setup])
            .current_dir(&origin)
            .status()
            .unwrap()
            .success()
    );
    let url = origin.to_str().unwrap().to_owned();
    let rev = git(&origin, &url, &["rev-parse", "HEAD"]).unwrap();
    let dest = tmp.path().join("dest");
    std::fs::create_dir(&dest).unwrap();
    git(&dest, &url, &["init", "--quiet"]).unwrap();
    let limits = Limits {
        file_bytes: BYTES_PER_MIB,
        ..ROOMY
    };
    let mut size_attempts = 0;
    let err = retry_with_backoff(FETCH_ATTEMPTS, Duration::ZERO, || {
        size_attempts += 1;
        git_within(
            &dest,
            &url,
            &["fetch", "--quiet", "--depth", "1", "--", &url, &rev],
            &limits,
        )
    })
    .unwrap_err();
    assert_eq!(size_attempts, 1, "size-limit error should not retry: {err}");
    assert!(err.to_string().contains("larger than 1 MiB"), "{err}");

    let mut mismatch_attempts = 0;
    let mismatch = retry_with_backoff(FETCH_ATTEMPTS, Duration::ZERO, || -> Result<(), _> {
        mismatch_attempts += 1;
        Err(PackageError::RevMismatch {
            url: url.clone(),
            expected: "a".repeat(40),
            actual: "b".repeat(40),
        })
    })
    .unwrap_err();
    assert_eq!(mismatch_attempts, 1);
    assert!(matches!(mismatch, PackageError::RevMismatch { .. }));
}

/// Why: an address without a repository was asked three times, with waits.
#[test]
fn an_address_without_a_repository_is_asked_once() {
    let tmp = tempfile::tempdir().unwrap();
    let url = tmp.path().join("gone").display().to_string();
    let mut attempts = 0;
    let err = retry_with_backoff(FETCH_ATTEMPTS, Duration::ZERO, || {
        attempts += 1;
        git(tmp.path(), &url, &["ls-remote", "--", &url])
    })
    .unwrap_err();
    assert_eq!(attempts, 1, "{err}");
}
