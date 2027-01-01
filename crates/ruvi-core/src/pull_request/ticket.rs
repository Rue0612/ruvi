//! Proof of what Ruvi sent for a plugin. A plugin that continues a pull
//! request names its branch and the texts that were accepted there, and Ruvi
//! pushes with the user's login. The ticket holds what really was, so Ruvi
//! needs no list.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Read as _, Write as _};
use std::path::{Path, PathBuf};

use sha2::{Digest as _, Sha256};

use super::standing::Standing;
use crate::persistence::create_private_dir;

/// Where the system gives random bytes.
const RANDOM_FILE: &str = "/dev/urandom";
const KEY_BYTES: usize = 32;
/// Bytes that SHA-256 takes at once, and what HMAC (RFC 2104) mixes with the
/// key.
const BLOCK_BYTES: usize = 64;
const INNER: u8 = 0x36;
const OUTER: u8 = 0x5c;
/// Between the parts of a ticket. A path that has one is left out of it.
const BREAK: char = '\n';
/// In place of a hash, for a file that was accepted as deleted.
const DELETED: &str = "-";

/// A pull request that gets more changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Continued {
    /// `owner/name` on GitHub.
    pub repository: String,
    pub branch: String,
    /// The last commit that was sent there.
    pub commit: String,
    /// What GitHub said of it. It is not part of the ticket.
    pub standing: Standing,
    /// The hash of each text that was accepted, or [`DELETED`], by its path
    /// in the repository.
    texts: BTreeMap<String, String>,
}

impl Continued {
    /// The branch `branch` of `repository`, at `commit`, without any text yet.
    #[must_use]
    pub const fn new(repository: String, branch: String, commit: String) -> Self {
        Self {
            repository,
            branch,
            commit,
            standing: Standing::Open,
            texts: BTreeMap::new(),
        }
    }

    /// The same texts on `branch`, at `commit`.
    #[must_use]
    pub fn moved(self, branch: String, commit: String) -> Self {
        Self {
            branch,
            commit,
            standing: Standing::Open,
            ..self
        }
    }

    /// Remembers that `path` was accepted with `text`, or without a file.
    pub fn accept(&mut self, path: String, text: Option<&str>) {
        if !path.contains(BREAK) {
            self.texts.insert(path, hash_of(text));
        }
    }

    /// Whether the pull request has a change of `path`.
    #[must_use]
    pub fn changes(&self, path: &str) -> bool {
        self.texts.contains_key(path)
    }

    /// Whether the pull request has a change of a file called `name`, in any
    /// folder and in any case.
    #[must_use]
    pub fn changes_any(&self, name: &str) -> bool {
        let mut names = self.texts.keys().filter_map(|path| path.rsplit('/').next());
        names.any(|known| known.eq_ignore_ascii_case(name))
    }

    /// The files that the pull request has a change of.
    pub(super) fn paths(&self) -> impl Iterator<Item = &str> {
        self.texts.keys().map(String::as_str)
    }

    /// Whether `path` was last accepted with just this `text`, or without a
    /// file.
    pub(super) fn has_last(&self, path: &str, text: Option<&str>) -> bool {
        self.texts.get(path) == Some(&hash_of(text))
    }

    /// Whether the user accepted `path` with `text`. No text is nobody's word:
    /// it only fits where there is no file or an empty one.
    #[must_use]
    pub fn accepted(&self, path: &str, text: &str) -> bool {
        text.is_empty() || self.texts.get(path) == Some(&hex(&Sha256::digest(text)))
    }

    /// Its lines: where it is, and then a hash and a path for each text.
    fn write(&self) -> String {
        let mut out = [&*self.repository, &self.branch, &self.commit].join("\n");
        for (path, hash) in &self.texts {
            out.extend([BREAK]);
            out.push_str(hash);
            out.push(' ');
            out.push_str(path);
        }
        out
    }

    fn read(written: &str) -> Option<Self> {
        let mut lines = written.split(BREAK).map(str::to_owned);
        let (repository, branch, commit) = (lines.next()?, lines.next()?, lines.next()?);
        let text = |line: String| {
            let (hash, path) = line.split_once(' ')?;
            Some((path.to_owned(), hash.to_owned()))
        };
        Some(Self {
            repository,
            branch,
            commit,
            standing: Standing::Open,
            texts: lines.map(text).collect::<Option<_>>()?,
        })
    }
}

/// Makes and opens tickets, with a key in a file that only the user reads.
#[derive(Clone, Debug, Default)]
pub struct Tickets {
    key_file: PathBuf,
}

impl Tickets {
    /// Tickets with the key in `key_file`, made at the first ticket.
    #[must_use]
    pub const fn new(key_file: PathBuf) -> Self {
        Self { key_file }
    }

    /// Whether the key is in `folder`, where plugins may read it.
    #[must_use]
    pub fn key_is_in(&self, folder: &Path) -> bool {
        // It can be missing now and made later.
        let real = self
            .key_file
            .ancestors()
            .find_map(|p| p.canonicalize().ok());
        self.key_file.starts_with(folder) || real.is_none_or(|real| real.starts_with(folder))
    }

    /// The ticket of `plugin` for `sent`.
    ///
    /// # Errors
    /// When the key can't be read or made.
    pub fn issue(&self, plugin: &str, sent: &Continued) -> io::Result<String> {
        let key = match read_key(&self.key_file) {
            Err(err) if err.kind() == io::ErrorKind::NotFound => make_key(&self.key_file)?,
            read => read?,
        };
        let written = sent.write();
        Ok(format!("{}{BREAK}{written}", seal(&key, plugin, &written)))
    }

    /// What Ruvi sent for `plugin` when it made `ticket`. `None` when it
    /// didn't make it.
    #[must_use]
    pub fn open(&self, plugin: &str, ticket: &str) -> Option<Continued> {
        let (seal, written) = ticket.split_once(BREAK)?;
        let right = self::seal(&read_key(&self.key_file).ok()?, plugin, written);
        // Every byte is looked at, so the time says nothing.
        let differ = right.bytes().zip(seal.bytes());
        let same = right.len() == seal.len() && differ.fold(0, |all, (a, b)| all | (a ^ b)) == 0;
        same.then(|| Continued::read(written)).flatten()
    }
}

fn read_key(file: &Path) -> io::Result<[u8; KEY_BYTES]> {
    let held = fs::read(file)?;
    // Not a shorter one, which could be guessed.
    held.try_into()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "not a key"))
}

/// Makes the key in `file`, or reads the one that another Ruvi just made.
fn make_key(file: &Path) -> io::Result<[u8; KEY_BYTES]> {
    let folder = file.parent().ok_or(io::ErrorKind::NotFound)?;
    create_private_dir(folder)?;
    let mut key = [0; KEY_BYTES];
    fs::File::open(RANDOM_FILE)?.read_exact(&mut key)?;
    // Only the user reads it from the start, and it is never there half.
    let mut made = tempfile::NamedTempFile::new_in(folder)?;
    made.write_all(&key)?;
    match made.persist_noclobber(file) {
        Ok(_) => Ok(key),
        Err(err) if err.error.kind() == io::ErrorKind::AlreadyExists => read_key(file),
        Err(err) => Err(err.error),
    }
}

fn seal(key: &[u8], plugin: &str, written: &str) -> String {
    // The name of a plugin has no NUL.
    hex(&hmac(key, [plugin, written].join("\0").as_bytes()))
}

/// What a ticket keeps of an accepted text, or of a deleted file.
fn hash_of(text: Option<&str>) -> String {
    text.map_or_else(|| DELETED.to_owned(), |text| hex(&Sha256::digest(text)))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// HMAC-SHA-256 of `text` with `key`, no longer than a block.
fn hmac(key: &[u8], text: &[u8]) -> [u8; 32] {
    let mixed = |with: u8| {
        let mut block = [with; BLOCK_BYTES];
        block.iter_mut().zip(key).for_each(|(to, byte)| *to ^= byte);
        block
    };
    let inner = Sha256::new().chain_update(mixed(INNER)).chain_update(text);
    let outer = Sha256::new().chain_update(mixed(OUTER));
    outer.chain_update(inner.finalize()).finalize().into()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Test cases 1 and 2 of RFC 4231.
    #[test]
    fn it_is_the_known_hmac() {
        assert_eq!(
            hex(&hmac(&[0x0b; 20], b"Hi There")),
            "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7"
        );
        assert_eq!(
            hex(&hmac(b"Jefe", b"what do ya want for nothing?")),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
    }

    #[test]
    fn a_ticket_holds_what_was_sent_for_one_plugin() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("state/key");
        let tickets = Tickets::new(file.clone());
        let mut sent = Continued::new("o/r".to_owned(), "ruvi/x".to_owned(), "abc".to_owned());
        sent.accept("a file".to_owned(), Some("one\n"));
        sent.accept("gone".to_owned(), Some("old\n"));
        sent.accept("gone".to_owned(), None);
        sent.accept("odd\nname".to_owned(), Some("x"));
        assert_eq!(tickets.open("a", "\n"), None, "no key yet");
        let ticket = tickets.issue("a", &sent).unwrap();
        // Another Ruvi has the same key.
        let opened = Tickets::new(file.clone()).open("a", &ticket).unwrap();
        assert_eq!(opened, sent);
        assert!(opened.accepted("a file", "one\n") && opened.accepted("new", ""));
        for (path, text) in [("a file", "two\n"), ("b", "one\n"), ("gone", "old\n")] {
            assert!(!opened.accepted(path, text), "{path}");
        }
        assert!(opened.changes("a file") && opened.changes("gone"));
        assert!(!opened.changes("b") && !opened.changes("odd\nname"));

        assert_eq!(tickets.open("b", &ticket), None);
        for (from, to) in [
            ("o/r", "o/s"),
            ("/x", "/y"),
            ("abc", "abd"),
            ("a file", "b"),
        ] {
            let other = ticket.replace(from, to);
            assert!(
                other != ticket && tickets.open("a", &other).is_none(),
                "{to}"
            );
        }
        assert_eq!(tickets.open("a", &ticket[1..]), None);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&file).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        fs::write(&file, "short").unwrap();
        assert!(tickets.issue("a", &sent).is_err());
    }

    #[test]
    fn a_name_is_found_in_every_folder() {
        let mut sent = Continued::new("o/r".to_owned(), "ruvi/x".to_owned(), "abc".to_owned());
        sent.accept("src/cargo.toml.rs".to_owned(), Some("x"));
        assert!(!sent.changes_any("cargo.toml"));
        sent.accept("tools/Cargo.toml".to_owned(), None);
        assert!(sent.changes_any("cargo.toml"));
    }

    #[test]
    fn a_folder_that_holds_the_key_is_known_before_there_is_one() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().canonicalize().unwrap();
        let tickets = Tickets::new(home.join("state/ruvi/key"));
        assert!(tickets.key_is_in(&home));
        assert!(!tickets.key_is_in(&home.join("project")));
    }
}
