use std::fs;

use super::*;
use crate::images::info::tests::png_bytes;

#[test]
fn named_and_pasted_images_go_and_the_rest_stays_text() {
    let dir = tempfile::tempdir().unwrap();
    let spaced = dir.path().join("my shot.png");
    let pasted = dir.path().join("pasted-1.png");
    let fake = dir.path().join("fake.png");
    fs::write(&spaced, png_bytes(2, 3)).unwrap();
    fs::write(&pasted, png_bytes(4, 5)).unwrap();
    fs::write(&fake, "text").unwrap();
    let mut images = Attachments::default();
    let mark = images.add_pasted(pasted.clone());
    let text = format!("look {mark} and {}\n{}", fake.display(), spaced.display());
    images.refresh(&text, None, 1024);
    assert_eq!(
        images.notes(),
        [
            "image 1 · PNG · 4×5 · 1 KB",
            "my shot.png · PNG · 2×3 · 1 KB"
        ]
    );
    let sent = images.take();
    assert_eq!(
        sent,
        [pasted.display().to_string(), spaced.display().to_string()]
    );
    assert_eq!(images.notes(), [] as [String; 0]);
}

#[test]
fn deleting_the_mark_drops_the_image_and_home_paths_open() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("a.png"), png_bytes(1, 1)).unwrap();
    let mut images = Attachments::default();
    images.add_pasted(dir.path().join("a.png"));
    images.refresh("nothing here", None, 1024);
    assert_eq!(images.notes(), [] as [String; 0]);
    images.refresh("'~/a.png'", Some(dir.path()), 1024);
    assert_eq!(images.notes().len(), 1);
}

#[test]
fn restored_images_appear_without_pasted_history_and_clear_on_take() {
    let dir = tempfile::tempdir().unwrap();
    let shot = dir.path().join("shot.png");
    fs::write(&shot, png_bytes(2, 3)).unwrap();
    let mut images = Attachments::default();
    assert!(images.is_empty());
    images.restore(&[shot.display().to_string()]);
    assert!(!images.is_empty());
    images.refresh("", None, 1024);
    assert_eq!(images.notes(), ["shot.png · PNG · 2×3 · 1 KB"]);
    assert_eq!(images.take(), [shot.display().to_string()]);
    assert!(images.is_empty());
    images.refresh("", None, 1024);
    assert_eq!(images.notes(), [] as [String; 0]);
}
