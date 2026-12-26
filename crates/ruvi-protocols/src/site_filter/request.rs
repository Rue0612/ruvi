//! The one request the filter takes: `CONNECT site:443`.

use std::collections::BTreeSet;
use std::io::Read;

use ruvi_core::site::Site;

/// Largest request head read before giving up.
pub(super) const MAX_HEAD_LEN: usize = 8 * 1024;
const CHUNK_LEN: usize = 1024;
const HEAD_END: &[u8] = b"\r\n\r\n";
/// Only HTTPS goes through: the target must end in this.
const HTTPS_SUFFIX: &str = ":443";

/// Why a request is turned away.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Refusal {
    /// Not a well-formed `CONNECT` request.
    Malformed,
    /// A site or a port the user did not allow.
    Denied,
}

/// An accepted request.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Connect {
    pub site: Site,
    /// Bytes sent after the head, to pass on once connected.
    pub early: Vec<u8>,
}

/// Reads one request and checks it against the `allowed` sites.
pub(super) fn read_connect(
    from: &mut impl Read,
    allowed: &BTreeSet<Site>,
) -> Result<Connect, Refusal> {
    let (head, early) = read_head(from)?;
    let head = std::str::from_utf8(&head).map_err(|_| Refusal::Malformed)?;
    let mut lines = head.split("\r\n");
    let target = parse_request_line(lines.next().unwrap_or_default())?;
    let site = allowed_site(target, allowed)?;
    let mut named = false;
    for line in lines {
        let (name, value) = parse_header(line)?;
        if name.eq_ignore_ascii_case("host") {
            // A second or different `Host` is how parsers are made to disagree.
            if named || allowed_site(value, allowed).as_ref() != Ok(&site) {
                return Err(Refusal::Denied);
            }
            named = true;
        }
    }
    Ok(Connect { site, early })
}

/// Splits what was read into the head, without its blank line, and the rest.
fn read_head(from: &mut impl Read) -> Result<(Vec<u8>, Vec<u8>), Refusal> {
    let mut read = Vec::new();
    let mut chunk = [0; CHUNK_LEN];
    loop {
        if let Some(end) = read.windows(HEAD_END.len()).position(|w| w == HEAD_END) {
            if end > MAX_HEAD_LEN {
                return Err(Refusal::Malformed);
            }
            let early = read.split_off(end + HEAD_END.len());
            read.truncate(end);
            return Ok((read, early));
        }
        let count = from.read(&mut chunk).map_err(|_| Refusal::Malformed)?;
        if count == 0 || read.len() > MAX_HEAD_LEN {
            return Err(Refusal::Malformed);
        }
        read.extend_from_slice(&chunk[..count]);
    }
}

/// The target of `CONNECT <target> HTTP/1.x`.
fn parse_request_line(line: &str) -> Result<&str, Refusal> {
    let mut words = line.split(' ');
    match (words.next(), words.next(), words.next(), words.next()) {
        (Some("CONNECT"), Some(target), Some("HTTP/1.1" | "HTTP/1.0"), None)
            if target.contains(':') && !line.contains(['\r', '\n']) =>
        {
            Ok(target)
        }
        _ => Err(Refusal::Malformed),
    }
}

fn parse_header(line: &str) -> Result<(&str, &str), Refusal> {
    if line.starts_with([' ', '\t']) || line.contains(['\r', '\n', '\0']) {
        return Err(Refusal::Malformed);
    }
    let (name, value) = line.split_once(':').ok_or(Refusal::Malformed)?;
    Ok((name, value.trim()))
}

/// The site of `name:443`, when the user allowed it.
fn allowed_site(target: &str, allowed: &BTreeSet<Site>) -> Result<Site, Refusal> {
    let name = target.strip_suffix(HTTPS_SUFFIX).ok_or(Refusal::Denied)?;
    let site: Site = name.parse().map_err(|_| Refusal::Denied)?;
    if allowed.contains(&site) {
        Ok(site)
    } else {
        Err(Refusal::Denied)
    }
}

#[cfg(test)]
#[path = "request_tests.rs"]
mod tests;
