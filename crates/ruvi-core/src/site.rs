//! The name of an internet site a plugin may reach (decision 0057).

use std::collections::BTreeSet;
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// Why a text is not a site name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SiteError {
    #[error("a site name has 1 to 253 characters")]
    Length,
    #[error("a site name has only ASCII letters, digits, `-` and `.`")]
    Character,
    #[error("a part between dots is empty, too long, or starts or ends with `-`")]
    Label,
    #[error("a site is a name, not an IP address")]
    Address,
    #[error("a site must be on the internet, not on this machine or network")]
    Local,
}

/// Longest domain name and longest part between two dots (RFC 1035).
const MAX_NAME_LEN: usize = 253;
const MAX_LABEL_LEN: usize = 63;
/// Endings that never name a site on the internet.
const LOCAL_ENDINGS: [&str; 3] = ["localhost", "local", "internal"];

/// A public domain name, lowercase. The only way to build one is to parse it,
/// so the config, the manifest and the filter all read a name the same way.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Site(String);

impl Site {
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The sites a plugin reaches: those its manifest `requested` that the user
/// `allowed`. One it never asked for stays closed, as with capabilities.
#[must_use]
pub fn granted_sites(requested: &[Site], allowed: &[Site]) -> BTreeSet<Site> {
    requested
        .iter()
        .filter(|site| allowed.contains(site))
        .cloned()
        .collect()
}

/// What to tell the user when `plugin` asks for sites they did not allow:
/// which ones, and the line that allows them in `table` of `config.toml`.
/// A [`Site`] is plain ASCII, so the text is safe to show and to copy.
#[must_use]
pub fn blocked_sites_message(
    plugin: &str,
    requested: &[Site],
    allowed: &[Site],
    table: &str,
) -> Option<String> {
    let mut line: Vec<&Site> = allowed.iter().collect();
    let mut blocked = Vec::new();
    for site in requested {
        if !line.contains(&site) {
            line.push(site);
            blocked.push(site.as_str());
        }
    }
    if blocked.is_empty() {
        return None;
    }
    let them = if blocked.len() == 1 { "it" } else { "them" };
    let line: Vec<String> = line.iter().map(|site| format!("\"{site}\"")).collect();
    Some(format!(
        "Plugin {plugin} can't reach {}.\nTo allow {them}, set this under {table} in config.toml \
         and restart Ruvi:\nsites = [{}]",
        blocked.join(", "),
        line.join(", ")
    ))
}

impl TryFrom<String> for Site {
    type Error = String;

    fn try_from(raw: String) -> Result<Self, Self::Error> {
        raw.parse()
            .map_err(|error: SiteError| format!("`{}`: {error}", raw.escape_debug()))
    }
}

impl From<Site> for String {
    fn from(site: Site) -> Self {
        site.0
    }
}

impl fmt::Display for Site {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for Site {
    type Err = SiteError;

    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        let name = raw.strip_suffix('.').unwrap_or(raw);
        if name.is_empty() || name.len() > MAX_NAME_LEN {
            return Err(SiteError::Length);
        }
        let allowed = |b: u8| b.is_ascii_alphanumeric() || b == b'-' || b == b'.';
        if !name.bytes().all(allowed) {
            return Err(SiteError::Character);
        }
        let name = name.to_ascii_lowercase();
        let bad_label = |label: &str| {
            label.is_empty()
                || label.len() > MAX_LABEL_LEN
                || label.starts_with('-')
                || label.ends_with('-')
        };
        if name.split('.').any(bad_label) {
            return Err(SiteError::Label);
        }
        let ending = name.rsplit('.').next().unwrap_or(&name);
        // A numeric ending is how resolvers read `127.1` or `0x7f.1`.
        if is_number(ending) {
            return Err(SiteError::Address);
        }
        if !name.contains('.') || LOCAL_ENDINGS.contains(&ending) {
            return Err(SiteError::Local);
        }
        Ok(Self(name))
    }
}

/// Decimal, or hexadecimal with `0x`.
fn is_number(label: &str) -> bool {
    match label.strip_prefix("0x") {
        Some(hex) => hex.bytes().all(|b| b.is_ascii_hexdigit()),
        None => label.bytes().all(|b| b.is_ascii_digit()),
    }
}

#[cfg(test)]
#[path = "site_tests.rs"]
mod tests;
