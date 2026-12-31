//! Checks on the GitHub Actions workflows that no pull request run covers.

use std::path::Path;

fn read_workflow(workflow: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.github/workflows")
        .join(workflow);
    std::fs::read_to_string(&path).unwrap()
}

fn concurrency_group(workflow: &str) -> String {
    read_workflow(workflow)
        .lines()
        .find_map(|line| line.trim().strip_prefix("group: "))
        .unwrap()
        .to_owned()
}

fn is_constant_checksum_tamper(line: &str) -> bool {
    let trimmed = line.trim();
    // Single-expression `sed` replacing the first character with one fixed
    // digit (e.g. `sed -i.orig 's/^./0/'`) is a no-op when a hash starts with
    // that digit.
    if trimmed.starts_with("sed ") && trimmed.contains("s/^./") && !trimmed.contains("s/^0/") {
        return true;
    }
    // PowerShell `-replace '^.', '0'` (or double-quoted) replaces the first
    // character with a fixed string instead of a conditional scriptblock.
    if let Some(after) = trimmed
        .split_once("-replace '^.', ")
        .or_else(|| trimmed.split_once("-replace \"^.\", "))
        .map(|(_, rest)| rest.trim_start())
        && (after.starts_with('\'') || after.starts_with('"'))
    {
        return true;
    }
    false
}

/// `release.yml` calls `ci.yml`, where `github.workflow` is the caller's
/// name. A shared group makes GitHub cancel the CI job as a deadlock, so a
/// version tag would never publish.
#[test]
fn release_and_the_ci_it_calls_use_different_concurrency_groups() {
    assert!(concurrency_group("ci.yml").contains("github.workflow"));
    assert!(!concurrency_group("release.yml").contains("github.workflow"));
}

/// `test-install` tampers with `SHA256SUMS` to verify that both installers
/// reject a bad digest. Replacing the leading character with a constant digit
/// (such as `0`) leaves any real hash starting with that digit unchanged, so
/// the negative test fails ~1/16 of the time per platform.
#[test]
fn release_checksum_tampering_flips_leading_zero_hashes() {
    // Guardrail self-check against the exact patterns that caused release
    // flakes on Linux and Windows.
    assert!(is_constant_checksum_tamper(
        r#"sed -i.orig 's/^./0/' "$RUNNER_TEMP/bad/SHA256SUMS""#
    ));
    assert!(is_constant_checksum_tamper(
        "(Get-Content $sums) -replace '^.', '0' | Set-Content $sums"
    ));

    let release = read_workflow("release.yml");
    for line in release.lines() {
        assert!(
            !is_constant_checksum_tamper(line),
            "release.yml uses constant-character checksum tampering: {line}"
        );
    }

    let unix_tamper = release
        .lines()
        .find(|line| line.contains("bad/SHA256SUMS") && line.contains("sed "))
        .expect("release.yml should tamper with bad/SHA256SUMS in the Unix test-install step");
    assert!(
        unix_tamper.contains("s/^0/1/") && unix_tamper.contains("s/^./0/"),
        "Unix checksum tampering should flip leading 0 to 1 and other digits to 0: {unix_tamper}"
    );

    let windows_tamper = release
        .lines()
        .find(|line| line.contains("$sums") && line.contains("-replace"))
        .expect("release.yml should tamper with $sums in the Windows test-install step");
    assert!(
        windows_tamper.contains("-replace '^.', {")
            && windows_tamper.contains("'0'")
            && windows_tamper.contains("'1'"),
        "Windows checksum tampering should conditionally flip leading 0 to 1 and other digits to 0: {windows_tamper}"
    );
}
