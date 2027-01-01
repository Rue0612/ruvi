//! What an image file is, read from its bytes and never from its name alone.

use std::fs::File;
use std::io::Read as _;
use std::path::Path;

use ruvi_core::sandbox::{LastLink, open_plain, open_without_links};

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

    /// The format `path`'s extension names, if Ruvi takes it. A viewer may be
    /// picked by name, so the name and the bytes must agree.
    fn from_path(path: &Path) -> Option<Self> {
        let extension = path.extension()?.to_str()?;
        if extension.eq_ignore_ascii_case("png") {
            Some(Self::Png)
        } else if extension.eq_ignore_ascii_case("jpg") || extension.eq_ignore_ascii_case("jpeg") {
            Some(Self::Jpeg)
        } else if extension.eq_ignore_ascii_case("gif") {
            Some(Self::Gif)
        } else if extension.eq_ignore_ascii_case("webp") {
            Some(Self::Webp)
        } else {
            None
        }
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
    let expected = Kind::from_path(path)?;
    #[cfg(test)]
    OPEN_COUNT.with(|count| count.set(count.get() + 1));
    inspect_file(
        open_plain(path, LastLink::Follow).ok()?,
        expected,
        max_bytes,
    )
}

/// Like [`inspect`], for a resolved path without links. Nothing is read behind
/// a link.
#[must_use]
pub fn inspect_without_links(real: &Path, max_bytes: u64) -> Option<Info> {
    let expected = Kind::from_path(real)?;
    #[cfg(test)]
    OPEN_COUNT.with(|count| count.set(count.get() + 1));
    inspect_file(open_without_links(real).ok()?, expected, max_bytes)
}

fn inspect_file(file: File, expected: Kind, max_bytes: u64) -> Option<Info> {
    let meta = file.metadata().ok()?;
    if meta.len() > max_bytes {
        return None;
    }
    let mut head = Vec::new();
    file.take(HEADER_BYTES).read_to_end(&mut head).ok()?;
    let (kind, width, height) = parse(&head)?;
    (kind == expected).then_some(Info {
        kind,
        width,
        height,
        bytes: meta.len(),
    })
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
thread_local! {
    static OPEN_COUNT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Runs `action` and returns its result alongside the number of `open_plain`
/// calls `inspect` made on this thread.
#[cfg(test)]
pub(crate) fn count_opens<R>(action: impl FnOnce() -> R) -> (R, usize) {
    let before = OPEN_COUNT.with(std::cell::Cell::get);
    let result = action();
    let after = OPEN_COUNT.with(std::cell::Cell::get);
    (result, after - before)
}

#[cfg(test)]
#[path = "info_tests.rs"]
pub(crate) mod tests;
