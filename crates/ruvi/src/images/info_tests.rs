use super::*;

pub(crate) fn png_bytes(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = PNG_MAGIC.to_vec();
    bytes.extend_from_slice(&[0, 0, 0, 13]);
    bytes.extend_from_slice(b"IHDR");
    bytes.extend_from_slice(&width.to_be_bytes());
    bytes.extend_from_slice(&height.to_be_bytes());
    bytes
}

#[test]
fn each_format_gives_its_size() {
    assert_eq!(parse(&png_bytes(1280, 720)), Some((Kind::Png, 1280, 720)));
    assert_eq!(parse(b"GIF89a\x02\x00\x03\x00"), Some((Kind::Gif, 2, 3)));
    let jpeg = b"\xff\xd8\xff\xe0\x00\x04ab\xff\xc0\x00\x11\x08\x00\x03\x00\x02";
    assert_eq!(parse(jpeg), Some((Kind::Jpeg, 2, 3)));
    let mut webp = b"RIFF\0\0\0\0WEBPVP8X\x0a\0\0\0\0\0\0\0".to_vec();
    webp.extend_from_slice(&[1, 0, 0, 2, 0, 0]);
    assert_eq!(parse(&webp), Some((Kind::Webp, 2, 3)));
}

#[test]
fn cut_or_foreign_bytes_are_not_an_image() {
    assert_eq!(parse(b"<svg xmlns='http://www.w3.org/2000/svg'/>"), None);
    assert_eq!(parse(&png_bytes(1, 1)[..18]), None);
    assert_eq!(parse(b"\xff\xd8\xff\xe0\xff\xff"), None);
    assert_eq!(parse(&png_bytes(0, 1)), None);
}

#[test]
fn name_and_bytes_must_agree_and_the_size_must_fit() {
    let dir = tempfile::tempdir().unwrap();
    let png = dir.path().join("a.PNG");
    let disguised = dir.path().join("a.sh");
    std::fs::write(&png, png_bytes(4, 5)).unwrap();
    std::fs::write(&disguised, png_bytes(4, 5)).unwrap();
    let info = inspect(&png, 1024).unwrap();
    assert_eq!(info.summary(), "PNG · 4×5 · 1 KB");
    assert_eq!(inspect(&disguised, 1024), None);
    assert_eq!(inspect(&png, 3), None);
    assert_eq!(inspect(dir.path(), 1024), None);
}

#[test]
fn non_image_extensions_never_open_files() {
    let dir = tempfile::tempdir().unwrap();
    let rs_file = dir.path().join("main.rs");
    let svg_file = dir.path().join("icon.svg");
    let no_ext = dir.path().join("README");
    let disguised = dir.path().join("script.sh");
    for path in [&rs_file, &svg_file, &no_ext, &disguised] {
        std::fs::write(path, png_bytes(4, 5)).unwrap();
    }

    let ((), opens) = count_opens(|| {
        for path in [&rs_file, &svg_file, &no_ext, &disguised] {
            assert_eq!(inspect(path, 1024), None);
        }
        assert_eq!(inspect(dir.path(), 1024), None);
    });
    assert_eq!(opens, 0, "unsupported extensions must not open files");

    // A mismatched supported extension still opens once and rejects on bytes.
    let wrong_ext = dir.path().join("photo.JPEG");
    std::fs::write(&wrong_ext, png_bytes(4, 5)).unwrap();
    let (res, opens) = count_opens(|| inspect(&wrong_ext, 1024));
    assert_eq!(res, None);
    assert_eq!(opens, 1);
}
