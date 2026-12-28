//! Proof that Ruvi made a branch for a plugin. A plugin that continues a pull
//! request names its branch, and Ruvi pushes there with the user's login. The
//! ticket keeps it to the branches it got, and Ruvi needs no list of them.

use std::fs;
use std::io::{self, Read as _, Write as _};
use std::path::{Path, PathBuf};

use sha2::{Digest as _, Sha256};

use crate::persistence::create_private_dir;

/// Where the system gives random bytes.
const RANDOM_FILE: &str = "/dev/urandom";
const KEY_BYTES: usize = 32;
/// Bytes that SHA-256 takes at once, and what HMAC (RFC 2104) mixes with the
/// key.
const BLOCK_BYTES: usize = 64;
const INNER: u8 = 0x36;
const OUTER: u8 = 0x5c;

/// Makes and checks tickets, with a key in a file that only the user reads.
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

    /// The ticket of `plugin` for `branch` of `repository`.
    ///
    /// # Errors
    /// When the key can't be read or made.
    pub fn issue(&self, plugin: &str, repository: &str, branch: &str) -> io::Result<String> {
        let key = match read_key(&self.key_file) {
            Err(err) if err.kind() == io::ErrorKind::NotFound => make_key(&self.key_file)?,
            read => read?,
        };
        Ok(ticket(&key, plugin, repository, branch))
    }

    /// Whether `ticket` is the one of `plugin` for `branch` of `repository`.
    #[must_use]
    pub fn check(&self, ticket: &str, plugin: &str, repository: &str, branch: &str) -> bool {
        read_key(&self.key_file).is_ok_and(|key| {
            let right = self::ticket(&key, plugin, repository, branch);
            // Every byte is looked at, so the time says nothing.
            let differ = right.bytes().zip(ticket.bytes());
            right.len() == ticket.len() && differ.fold(0, |all, (a, b)| all | (a ^ b)) == 0
        })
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

fn ticket(key: &[u8], plugin: &str, repository: &str, branch: &str) -> String {
    // Only the last one comes from the plugin and could hold a NUL.
    let what = [plugin, repository, branch].join("\0");
    hmac(key, what.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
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
        let hex = |bytes: [u8; 32]| bytes.map(|byte| format!("{byte:02x}")).concat();
        assert_eq!(
            hex(hmac(&[0x0b; 20], b"Hi There")),
            "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7"
        );
        assert_eq!(
            hex(hmac(b"Jefe", b"what do ya want for nothing?")),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
    }

    #[test]
    fn a_ticket_is_for_one_plugin_repository_and_branch() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("state/key");
        let tickets = Tickets::new(file.clone());
        assert!(!tickets.check("", "a", "o/r", "ruvi/x"), "no key yet");
        let ticket = tickets.issue("a", "o/r", "ruvi/x").unwrap();
        // Another Ruvi has the same key.
        let other = Tickets::new(file.clone());
        assert!(other.check(&ticket, "a", "o/r", "ruvi/x"));
        for (plugin, repository, branch) in [
            ("b", "o/r", "ruvi/x"),
            ("a", "o/other", "ruvi/x"),
            ("a", "o/r", "ruvi/y"),
            ("a", "o/r", "main"),
        ] {
            assert!(!tickets.check(&ticket, plugin, repository, branch));
        }
        assert!(!tickets.check(&ticket[1..], "a", "o/r", "ruvi/x"));
        assert!(!tickets.check("", "a", "o/r", "ruvi/x"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&file).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        fs::write(&file, "short").unwrap();
        assert!(tickets.issue("a", "o/r", "ruvi/x").is_err());
    }
}
