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

#[test]
fn non_zero_exit_surfaces_stderr_and_empty_output_reports_no_image() {
    let mut pasted = Pasted::default();
    let failing = vec![
        "sh".to_owned(),
        "-c".to_owned(),
        "echo 'clipboard target image/png not available' >&2; exit 2".to_owned(),
    ];
    let err = pasted.save(&failing, 1024).unwrap_err();
    assert!(err.contains("exit 2"), "expected exit status in: {err}");
    assert!(
        err.contains("clipboard target image/png not available"),
        "expected stderr text in: {err}"
    );

    let empty = vec!["true".to_owned()];
    let err = pasted.save(&empty, 1024).unwrap_err();
    assert_eq!(err, "there is no image copied");
}

#[test]
fn png_jpeg_gif_and_webp_clipboard_outputs_save_with_matching_extensions() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("copied");
    let mut pasted = Pasted::default();
    let cases = [
        (crate::images::info::tests::png_bytes(2, 3), "png"),
        (crate::images::info::tests::jpeg_bytes(4, 5), "jpg"),
        (crate::images::info::tests::gif_bytes(6, 7), "gif"),
        (crate::images::info::tests::webp_bytes(8, 9), "webp"),
    ];
    for (bytes, ext) in cases {
        fs::write(&source, &bytes).unwrap();
        let path = pasted.save(&cat(&source), 1024).unwrap();
        assert_eq!(path.extension().and_then(|e| e.to_str()), Some(ext));
        assert!(crate::images::info::inspect(&path, 1024).is_ok());
    }
}
