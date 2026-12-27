//! The strict reading of an HTTP/1 head that everything Ruvi answers shares.

/// Largest head of a program's request read before giving up.
pub(crate) const MAX_HEAD_LEN: usize = 8 * 1024;
/// What ends a head.
pub(crate) const HEAD_END: &[u8] = b"\r\n\r\n";

/// Where the head in `read` ends, before its blank line.
pub(crate) fn find_end(read: &[u8]) -> Option<usize> {
    read.windows(HEAD_END.len()).position(|w| w == HEAD_END)
}

/// The name and value of a header line, `None` when it isn't well-formed.
pub(crate) fn parse_header(line: &str) -> Option<(&str, &str)> {
    if line.starts_with([' ', '\t']) || line.contains(['\r', '\n', '\0']) {
        return None;
    }
    let (name, value) = line.split_once(':')?;
    Some((name, value.trim()))
}
