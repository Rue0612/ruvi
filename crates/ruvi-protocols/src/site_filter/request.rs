//! The one request the filter takes: `CONNECT site:443`.

use std::collections::BTreeSet;
use std::fmt;
use std::io::Read;

use ruvi_core::site::Site;

use crate::http_head::{HEAD_END, MAX_HEAD_LEN, find_end, parse_header};

const CHUNK_LEN: usize = 1024;
/// Only HTTPS goes through: the target must end in this.
const HTTPS_SUFFIX: &str = ":443";
const HTTPS_PORT: u16 = 443;

/// Why a request is turned away.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Refusal {
    /// Not a well-formed `CONNECT` request.
    Malformed,
    /// A site or a port the user did not allow.
    Denied(Target),
}

/// What a denied request was for. It holds no text that the plugin wrote
/// freely, because the user reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Target {
    /// A site, on the port for HTTPS.
    Site(Site),
    /// A site on another port.
    Port(Site, u16),
    /// What no list of sites can hold, such as an IP address.
    NoSite,
}

impl Target {
    fn of(target: &str) -> Self {
        let Some((name, port)) = target.rsplit_once(':') else {
            return Self::NoSite;
        };
        match (name.parse(), port.parse()) {
            (Ok(site), Ok(HTTPS_PORT)) => Self::Site(site),
            (Ok(site), Ok(port)) => Self::Port(site, port),
            _ => Self::NoSite,
        }
    }
}

impl fmt::Display for Target {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Site(site) => write!(f, "{site}"),
            Self::Port(site, port) => write!(f, "port {port} of {site}"),
            Self::NoSite => f.write_str("an address that isn't a site's name"),
        }
    }
}

/// An accepted request.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Connect {
    pub site: Site,
    /// Bytes sent after the head, to pass on once connected.
    pub early: Vec<u8>,
}

/// Reads one request and checks it against the sites `allowed` once it is
/// whole: a client may take long to send it.
pub(super) fn read_connect(
    from: &mut impl Read,
    allowed: impl FnOnce() -> BTreeSet<Site>,
) -> Result<Connect, Refusal> {
    let (head, early) = read_head(from)?;
    let allowed = &allowed();
    let head = std::str::from_utf8(&head).map_err(|_| Refusal::Malformed)?;
    let mut lines = head.split("\r\n");
    let target = parse_request_line(lines.next().unwrap_or_default())?;
    let site = allowed_site(target, allowed)?;
    let mut named = false;
    for line in lines {
        let (name, value) = parse_header(line).ok_or(Refusal::Malformed)?;
        if name.eq_ignore_ascii_case("host") {
            // A second or different `Host` is how parsers are made to disagree.
            if named || allowed_site(value, allowed).as_ref() != Ok(&site) {
                return Err(Refusal::Denied(Target::of(value)));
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
        if let Some(end) = find_end(&read) {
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

/// The site of `name:443`, when the user allowed it.
fn allowed_site(target: &str, allowed: &BTreeSet<Site>) -> Result<Site, Refusal> {
    target
        .strip_suffix(HTTPS_SUFFIX)
        .and_then(|name| name.parse().ok())
        .filter(|site| allowed.contains(site))
        .ok_or_else(|| Refusal::Denied(Target::of(target)))
}

#[cfg(test)]
#[path = "request_tests.rs"]
mod tests;
