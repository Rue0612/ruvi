use std::os::unix::fs::PermissionsExt;

use super::*;

fn cat(path: &Path) -> Vec<String> {
    vec!["cat".to_owned(), path.display().to_string()]
}

#[test]
fn a_copied_png_is_kept_private_and_goes_with_ruvi() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("copied");
    fs::write(&source, crate::images::info::tests::png_bytes(2, 3)).unwrap();
    let mut pasted = Pasted::default();
    let path = pasted.save(&cat(&source), 1024).unwrap();
    let mode = fs::metadata(&path).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    assert!(crate::images::info::inspect(&path, 1024).is_ok());
    drop(pasted);
    assert!(!path.exists());
}

#[test]
fn text_an_oversized_image_and_no_program_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("copied");
    let mut pasted = Pasted::default();
    fs::write(&source, "just text").unwrap();
    assert!(pasted.save(&cat(&source), 1024).is_err());
    fs::write(&source, crate::images::info::tests::png_bytes(2, 3)).unwrap();
    assert!(
        pasted
            .save(&cat(&source), 8)
            .unwrap_err()
            .contains("too large")
    );
    assert!(pasted.save(&[], 1024).is_err());
}

fn sh(script: &str) -> Vec<String> {
    ["sh", "-c", script].map(str::to_owned).to_vec()
}

#[track_caller]
fn refusal(command: &[String]) -> String {
    Pasted::default().save(command, 1024).unwrap_err()
}

#[test]
fn what_the_program_says_is_told() {
    let script = "echo; echo 'Error: target image/png not available' >&2; exit 1";
    assert_eq!(
        refusal(&sh(script)),
        "`sh` gave no image: Error: target image/png not available"
    );
    let long = refusal(&sh("yes long | head -c 300000 | tr -d '\\n' >&2"));
    assert!(long.ends_with('…'), "{long}");
    assert!(long.chars().count() < 250, "{long}");
}

#[test]
fn a_silent_program_and_copied_text_are_told_apart() {
    assert_eq!(refusal(&sh("exit 1")), "there is no image copied");
    assert_eq!(
        refusal(&sh("echo some text")),
        "what was copied is not an image"
    );
    assert_eq!(
        refusal(&sh("printf 'GIF89a\\002\\000\\003\\000'")),
        "the copied image is GIF, and `[images] paste` must write PNG"
    );
}

#[test]
fn a_program_that_is_missing_or_hangs_is_named() {
    assert_eq!(
        refusal(&["ruvi-no-such-program".to_owned()]),
        "`ruvi-no-such-program` was not found"
    );
    assert_eq!(
        refusal(&sh("exec sleep 30")),
        "`sh` took longer than 2 seconds"
    );
}

#[test]
fn the_usual_programs_name_their_package() {
    assert_eq!(
        not_found("wl-paste"),
        "`wl-paste` is not installed: get `wl-clipboard` from your system's package manager"
    );
    assert!(not_found("/usr/bin/xclip").contains("get `xclip`"));
}

/// A program may write a lot of warnings and still give the image.
#[test]
fn many_warnings_do_not_stop_an_image() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("copied");
    fs::write(&source, crate::images::info::tests::png_bytes(2, 3)).unwrap();
    let script = format!("yes | head -c 300000 >&2; cat {}", source.display());
    assert!(Pasted::default().save(&sh(&script), 1024).is_ok());
}
