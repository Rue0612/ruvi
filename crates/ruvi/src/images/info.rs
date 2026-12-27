//! What an image file is, read from its bytes and never from its name alone.

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

/// Bytes read to find the size: a JPEG may carry a large profile before it.
const HEADER_BYTES: u64 = 256 * 1024;
const PNG_MAGIC: &[u8] = b"\x89PNG\r\n\x1a\n";

/// The formats Ruvi takes. SVG is left out: it can carry scripts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Png,
    Jpeg,
    Gif,
    Webp,
}

impl Kind {
    const fn name(self) -> &'static str {
        match self {
            Self::Png => "PNG",
            Self::Jpeg => "JPEG",
            Self::Gif => "GIF",
            Self::Webp => "WebP",
        }
    }

    /// Whether `path` is named as this format is. A viewer may be picked by
    /// name, so the name and the bytes must agree.
    fn is_named(self, path: &Path) -> bool {
        let Some(extension) = path.extension().and_then(|e| e.to_str()) else {
            return false;
        };
        let names: &[&str] = match self {
            Self::Png => &["png"],
            Self::Jpeg => &["jpg", "jpeg"],
            Self::Gif => &["gif"],
            Self::Webp => &["webp"],
        };
        names.iter().any(|n| extension.eq_ignore_ascii_case(n))
    }
}

/// One image on disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Info {
    pub kind: Kind,
    pub width: u32,
    pub height: u32,
    pub bytes: u64,
}

impl Info {
    /// `PNG · 1280×720 · 84 KB`.
    #[must_use]
    pub fn summary(&self) -> String {
        format!(
            "{} · {}×{} · {}",
            self.kind.name(),
            self.width,
            self.height,
            shown_size(self.bytes)
        )
    }
}

fn shown_size(bytes: u64) -> String {
    const KB: u64 = 1024;
    const MB: u64 = KB * KB;
    if bytes < MB {
        format!("{} KB", bytes.div_ceil(KB))
    } else {
        format!("{}.{} MB", bytes / MB, bytes % MB * 10 / MB)
    }
}

/// The image at `path`, when it is a regular file of at most `max_bytes`
/// whose bytes and name say the same format.
#[must_use]
pub fn inspect(path: &Path, max_bytes: u64) -> Option<Info> {
    // Checked before opening: opening a pipe would block the editor.
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > max_bytes {
        return None;
    }
    let head = read_head(path).ok()?;
    let (kind, width, height) = parse(&head)?;
    let info = Info {
        kind,
        width,
        height,
        bytes: meta.len(),
    };
    kind.is_named(path).then_some(info)
}

fn read_head(path: &Path) -> io::Result<Vec<u8>> {
    let mut head = Vec::new();
    File::open(path)?
        .take(HEADER_BYTES)
        .read_to_end(&mut head)?;
    Ok(head)
}

/// The format and size that the first bytes of a file declare.
#[must_use]
pub fn parse(head: &[u8]) -> Option<(Kind, u32, u32)> {
    let (kind, size) = if head.starts_with(PNG_MAGIC) {
        (Kind::Png, png(head))
    } else if head.starts_with(b"\xff\xd8\xff") {
        (Kind::Jpeg, jpeg(head))
    } else if head.starts_with(b"GIF87a") || head.starts_with(b"GIF89a") {
        (Kind::Gif, gif(head))
    } else if head.starts_with(b"RIFF") && head.get(8..12) == Some(b"WEBP") {
        (Kind::Webp, webp(head))
    } else {
        return None;
    };
    let (width, height) = size?;
    (width > 0 && height > 0).then_some((kind, width, height))
}

/// `N` bytes at `at`.
fn take<const N: usize>(head: &[u8], at: usize) -> Option<[u8; N]> {
    head.get(at..at.checked_add(N)?)?.try_into().ok()
}

fn le24(head: &[u8], at: usize) -> Option<u32> {
    let [a, b, c] = take(head, at)?;
    Some(u32::from_le_bytes([a, b, c, 0]))
}

fn png(head: &[u8]) -> Option<(u32, u32)> {
    let width = u32::from_be_bytes(take(head, 16)?);
    Some((width, u32::from_be_bytes(take(head, 20)?)))
}

fn gif(head: &[u8]) -> Option<(u32, u32)> {
    let width = u16::from_le_bytes(take(head, 6)?);
    Some((width.into(), u16::from_le_bytes(take(head, 8)?).into()))
}

/// Walks the segments up to the frame header.
fn jpeg(head: &[u8]) -> Option<(u32, u32)> {
    let mut at = 2;
    loop {
        let [mark, code] = take(head, at)?;
        if mark != 0xff {
            return None;
        }
        // A frame header: every `SOF` but the table and arithmetic codes.
        if matches!(code, 0xc0..=0xcf) && !matches!(code, 0xc4 | 0xc8 | 0xcc) {
            let height = u16::from_be_bytes(take(head, at + 5)?);
            let width = u16::from_be_bytes(take(head, at + 7)?);
            return Some((width.into(), height.into()));
        }
        // Fill bytes before a marker.
        at += if code == 0xff {
            1
        } else {
            2 + usize::from(u16::from_be_bytes(take(head, at + 2)?))
        };
    }
}

fn webp(head: &[u8]) -> Option<(u32, u32)> {
    const SIZE_MASK: u32 = 0x3fff;
    match &take::<4>(head, 12)? {
        b"VP8X" => Some((le24(head, 24)? + 1, le24(head, 27)? + 1)),
        b"VP8L" => {
            let bits = u32::from_le_bytes(take(head, 21)?);
            Some(((bits & SIZE_MASK) + 1, ((bits >> 14) & SIZE_MASK) + 1))
        }
        b"VP8 " => {
            let width = u32::from(u16::from_le_bytes(take(head, 26)?)) & SIZE_MASK;
            let height = u32::from(u16::from_le_bytes(take(head, 28)?)) & SIZE_MASK;
            Some((width, height))
        }
        _ => None,
    }
}

#[cfg(test)]
#[path = "info_tests.rs"]
pub(crate) mod tests;
