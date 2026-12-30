//! `file://` URIs for local paths.
//!
//! `lsp-types` 0.97 has no path conversion, so this percent-encodes every
//! byte outside RFC 3986 `unreserved` plus `/` (and `:` after a Windows drive
//! letter), which round-trips through every server Ruvi targets.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use lsp_types::Uri;

fn keep(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~' | b'/')
}

/// Converts an absolute path to a `file://` URI. Returns `None` for relative
/// paths or paths that are not valid UTF-8 on Windows.
#[must_use]
pub fn path_to_uri(path: &Path) -> Option<Uri> {
    if !path.is_absolute() {
        return None;
    }
    let mut out = String::from("file://");
    #[cfg(windows)]
    {
        let text = path.to_str()?.replace('\\', "/");
        out.push('/');
        let (drive, rest) = text.split_at(2.min(text.len()));
        out.push_str(drive);
        encode_into(rest.as_bytes(), &mut out);
    }
    #[cfg(not(windows))]
    {
        use std::os::unix::ffi::OsStrExt;
        encode_into(path.as_os_str().as_bytes(), &mut out);
    }
    Some(Uri::from(out))
}

fn encode_into(bytes: &[u8], out: &mut String) {
    for &byte in bytes {
        if keep(byte) {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
}

/// Converts a `file://` URI back to a path. Returns `None` for other schemes.
#[must_use]
pub fn uri_to_path(uri: &Uri) -> Option<PathBuf> {
    // A URI is plain ASCII with no spaces or control characters; a server
    // that sends anything else names no file.
    if !uri.0.bytes().all(|byte| byte.is_ascii_graphic()) {
        return None;
    }
    let rest = uri.0.strip_prefix("file://")?;
    // Skip an authority such as `localhost`.
    let path = &rest[rest.find('/')?..];
    let path = path.split(['?', '#']).next().unwrap_or(path);
    let bytes = decode(path)?;
    #[cfg(windows)]
    {
        let text = String::from_utf8(bytes).ok()?;
        let text = text.strip_prefix('/').unwrap_or(&text);
        Some(PathBuf::from(text.replace('/', "\\")))
    }
    #[cfg(not(windows))]
    {
        use std::os::unix::ffi::OsStringExt;
        Some(PathBuf::from(std::ffi::OsString::from_vec(bytes)))
    }
}

fn decode(text: &str) -> Option<Vec<u8>> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = text.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    Some(out)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn round_trips_paths_with_special_characters() {
        for path in [
            "/home/rue/ruvi/src/main.rs",
            "/tmp/a b/ção#1?.rs",
            "/x/%41/[y]",
        ] {
            let uri = path_to_uri(Path::new(path)).unwrap();
            assert!(uri.0.starts_with("file:///"), "{}", uri.0);
            assert_eq!(uri_to_path(&uri).unwrap(), PathBuf::from(path), "{}", uri.0);
        }
        let uri = path_to_uri(Path::new("/tmp/a b")).unwrap();
        assert_eq!(uri.0, "file:///tmp/a%20b");
    }

    #[test]
    fn rejects_relative_paths_and_other_schemes() {
        assert!(path_to_uri(Path::new("src/main.rs")).is_none());
        assert!(uri_to_path(&Uri::from("https://example.com/x")).is_none());
        assert_eq!(
            uri_to_path(&Uri::from("file://localhost/etc/hosts")),
            Some(PathBuf::from("/etc/hosts"))
        );
    }

    #[test]
    fn rejects_text_that_is_not_a_uri() {
        for text in [
            "file:///a b",
            "file:///a\u{1b}[2J",
            "file:///a\n",
            "file:///ção",
        ] {
            assert!(uri_to_path(&Uri::from(text)).is_none(), "{text:?}");
        }
    }
}
