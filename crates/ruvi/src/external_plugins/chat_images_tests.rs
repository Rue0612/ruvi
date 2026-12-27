use super::*;
use crate::images::info::tests::png_bytes;

#[test]
fn a_card_says_what_the_image_is_and_only_real_images_open() {
    let dir = tempfile::tempdir().unwrap();
    let real = dir.path().join("shot.png");
    let fake = dir.path().join("fake.png");
    std::fs::write(&real, png_bytes(1280, 720)).unwrap();
    std::fs::write(&fake, "#!/bin/sh").unwrap();
    let options = ImagesConfig {
        open: Vec::new(),
        ..ImagesConfig::default()
    };
    let (text, path) = card(&real.display().to_string(), &options);
    assert_eq!(text, format!("shot.png · PNG · 1280×720 · 1 KB\n{HINT}"));
    assert_eq!(path, Some(real.clone()));
    assert_eq!(card(&fake.display().to_string(), &options).1, None);
    assert_eq!(card("relative.png", &options).1, None);
    assert!(open(&fake, &options).unwrap().contains("not a PNG"));
    assert!(open(&real, &options).unwrap().contains("could not start"));
}
