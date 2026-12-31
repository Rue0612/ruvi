use super::*;

pub(crate) fn png_bytes(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = PNG_MAGIC.to_vec();
    bytes.extend_from_slice(&[0, 0, 0, 13]);
    bytes.extend_from_slice(b"IHDR");
    bytes.extend_from_slice(&width.to_be_bytes());
    bytes.extend_from_slice(&height.to_be_bytes());
    bytes
}

pub(crate) fn jpeg_bytes(width: u16, height: u16) -> Vec<u8> {
    let mut bytes = b"\xff\xd8\xff\xe0\x00\x04ab\xff\xc0\x00\x11\x08".to_vec();
    bytes.extend_from_slice(&height.to_be_bytes());
    bytes.extend_from_slice(&width.to_be_bytes());
    bytes
}

pub(crate) fn gif_bytes(width: u16, height: u16) -> Vec<u8> {
    let mut bytes = b"GIF89a".to_vec();
    bytes.extend_from_slice(&width.to_le_bytes());
    bytes.extend_from_slice(&height.to_le_bytes());
    bytes
}

pub(crate) fn webp_bytes(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = b"RIFF\0\0\0\0WEBPVP8X\x0a\0\0\0\0\0\0\0".to_vec();
    let w = (width - 1).to_le_bytes();
    let h = (height - 1).to_le_bytes();
    bytes.extend_from_slice(&[w[0], w[1], w[2], h[0], h[1], h[2]]);
    bytes
}

#[test]
fn each_format_gives_its_size() {
    assert_eq!(parse(&png_bytes(1280, 720)), Some((Kind::Png, 1280, 720)));
    assert_eq!(parse(&gif_bytes(2, 3)), Some((Kind::Gif, 2, 3)));
    assert_eq!(parse(&jpeg_bytes(2, 3)), Some((Kind::Jpeg, 2, 3)));
    assert_eq!(parse(&webp_bytes(2, 3)), Some((Kind::Webp, 2, 3)));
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
    let mismatched = dir.path().join("a.jpg");
    let svg = dir.path().join("icon.svg");
    let missing = dir.path().join("missing.png");
    let unreadable_dir = dir.path().join("folder.png");
    let data = png_bytes(4, 5);
    std::fs::write(&png, &data).unwrap();
    std::fs::write(&mismatched, &data).unwrap();
    std::fs::write(&svg, "<svg xmlns='http://www.w3.org/2000/svg'/>").unwrap();
    std::fs::create_dir(&unreadable_dir).unwrap();
    let info = inspect(&png, 1024).unwrap();
    assert_eq!(info.summary(), "PNG · 4×5 · 1 KB");
    assert_eq!(
        inspect(&mismatched, 1024),
        Err(InspectError::ExtensionMismatch { kind: Kind::Png })
    );
    assert_eq!(
        inspect(&png, 3),
        Err(InspectError::TooLarge {
            bytes: data.len() as u64,
            max_bytes: 3,
        })
    );
    assert_eq!(inspect(&svg, 1024), Err(InspectError::UnsupportedFormat));
    assert_eq!(inspect(&missing, 1024), Err(InspectError::NotFound));
    assert_eq!(
        inspect(&unreadable_dir, 1024),
        Err(InspectError::Unreadable)
    );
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
            assert_eq!(inspect(path, 1024), Err(InspectError::UnsupportedFormat));
        }
        assert_eq!(
            inspect(dir.path(), 1024),
            Err(InspectError::UnsupportedFormat)
        );
    });
    assert_eq!(opens, 0, "unsupported extensions must not open files");

    // A mismatched supported extension still opens once and rejects on bytes.
    let wrong_ext = dir.path().join("photo.JPEG");
    std::fs::write(&wrong_ext, png_bytes(4, 5)).unwrap();
    let (res, opens) = count_opens(|| inspect(&wrong_ext, 1024));
    assert_eq!(
        res,
        Err(InspectError::ExtensionMismatch { kind: Kind::Png })
    );
    assert_eq!(opens, 1);
}
