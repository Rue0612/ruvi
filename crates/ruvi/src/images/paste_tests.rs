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
    assert!(crate::images::info::inspect(&path, 1024).is_some());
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
