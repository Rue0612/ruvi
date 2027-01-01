//! What an image file is, read from its bytes and never from its name alone.

use std::fmt;
use std::fs::File;
use std::io::{self, ErrorKind, Read as _};
use std::path::Path;

use ruvi_core::sandbox::{LastLink, open_plain, open_without_links};

/// Bytes read to find the size: a JPEG may carry a large profile before it.
const HEADER_BYTES: u64 = 256 * 1024;
const PNG_MAGIC: &[u8] = b"\x89PNG\r\n\x1a\n";

/// Names of image formats that Ruvi doesn't take, to say so.
const OTHER_FORMATS: &[&str] = &["svg", "bmp", "tif", "tiff", "avif", "heic"];

/// The formats Ruvi takes. SVG is left out: it can carry scripts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Png,
    Jpeg,
    Gif,
    Webp,
}

impl Kind {
    pub(super) const fn name(self) -> &'static str {
        match self {
            Self::Png => "PNG",
            Self::Jpeg => "JPEG",
            Self::Gif => "GIF",
            Self::Webp => "WebP",
        }
    }

    const fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
            Self::Gif => "gif",
            Self::Webp => "webp",
        }
    }

    /// The format `path`'s extension names, if Ruvi takes it. A viewer may be
    /// picked by name, so the name and the bytes must agree.
    fn from_path(path: &Path) -> Result<Self, Problem> {
        let extension = path.extension().and_then(|extension| extension.to_str());
        let extension = extension.ok_or(Problem::OtherName)?;
        if extension.eq_ignore_ascii_case("png") {
            Ok(Self::Png)
        } else if extension.eq_ignore_ascii_case("jpg") || extension.eq_ignore_ascii_case("jpeg") {
            Ok(Self::Jpeg)
        } else if extension.eq_ignore_ascii_case("gif") {
            Ok(Self::Gif)
        } else if extension.eq_ignore_ascii_case("webp") {
            Ok(Self::Webp)
        } else if OTHER_FORMATS
            .iter()
            .any(|other| extension.eq_ignore_ascii_case(other))
        {
            Err(Problem::OtherFormat)
        } else {
            Err(Problem::OtherName)
        }
    }
}

/// Why a file is not an image that Ruvi takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    /// Its name isn't one of an image.
    OtherName,
    /// Its name is one of an image, in a format Ruvi doesn't take.
    OtherFormat,
    Missing,
    /// A folder, a pipe or a device.
    NotAFile,
    Unreadable(ErrorKind),
    TooLarge {
        most: u64,
    },
    NotAnImage,
    /// It is an image of this format, and its name says another.
    WrongName(Kind),
}

impl From<io::Error> for Problem {
    fn from(err: io::Error) -> Self {
        match err.kind() {
            ErrorKind::NotFound | ErrorKind::NotADirectory => Self::Missing,
            // What `open_plain` says.
            ErrorKind::InvalidInput => Self::NotAFile,
            kind => Self::Unreadable(kind),
        }
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::OtherName | Self::OtherFormat => {
                f.write_str("only PNG, JPEG, GIF and WebP images can go")
            }
            Self::Missing => f.write_str("no such file"),
            Self::NotAFile => f.write_str("not a plain file"),
            Self::Unreadable(kind) => write!(f, "{kind}"),
            Self::TooLarge { most } => {
                write!(f, "larger than {} (`[images] max_bytes`)", shown_size(most))
            }
            Self::NotAnImage => f.write_str("its content is not a PNG, JPEG, GIF or WebP image"),
            Self::WrongName(kind) => write!(
                f,
                "its content is {}, so its name must end in .{}",
                kind.name(),
                kind.extension()
            ),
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
///
/// # Errors
/// Why it isn't.
pub fn inspect(path: &Path, max_bytes: u64) -> Result<Info, Problem> {
    let expected = Kind::from_path(path)?;
    #[cfg(test)]
    OPEN_COUNT.with(|count| count.set(count.get() + 1));
    inspect_file(open_plain(path, LastLink::Follow)?, expected, max_bytes)
}

/// Like [`inspect`], for a resolved path without links. Nothing is read behind
/// a link.
///
/// # Errors
/// As [`inspect`].
pub fn inspect_without_links(real: &Path, max_bytes: u64) -> Result<Info, Problem> {
    let expected = Kind::from_path(real)?;
    #[cfg(test)]
    OPEN_COUNT.with(|count| count.set(count.get() + 1));
    inspect_file(open_without_links(real)?, expected, max_bytes)
}

fn inspect_file(file: File, expected: Kind, max_bytes: u64) -> Result<Info, Problem> {
    let bytes = file.metadata()?.len();
    if bytes > max_bytes {
        return Err(Problem::TooLarge { most: max_bytes });
    }
    let mut head = Vec::new();
    file.take(HEADER_BYTES).read_to_end(&mut head)?;
    let (kind, width, height) = parse(&head).ok_or(Problem::NotAnImage)?;
    if kind != expected {
        return Err(Problem::WrongName(kind));
    }
    Ok(Info {
        kind,
        width,
        height,
        bytes,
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
