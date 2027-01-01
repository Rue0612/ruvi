//! Programs a maker signs (decision 0058). They are published in a local
//! directory through `file://` and signed with throwaway keys, so these
//! tests need `gpg` and `gpgv` but no network.

use super::*;
use crate::needs::{self, Need};

const PROGRAM: &[u8] = b"#!/bin/sh\necho program\n";

struct Maker {
    dir: tempfile::TempDir,
}

impl Maker {
    fn new() -> Self {
        let maker = Self {
            dir: tempfile::tempdir().unwrap(),
        };
        std::fs::create_dir(maker.path("site")).unwrap();
        maker
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// Runs `gpg` with a home of its own for each `who`.
    fn gpg(&self, who: &str, args: &[&str]) -> String {
        use std::os::unix::fs::PermissionsExt;
        let home = self.path(who);
        std::fs::create_dir_all(&home).unwrap();
        std::fs::set_permissions(&home, std::fs::Permissions::from_mode(0o700)).unwrap();
        let out = std::process::Command::new("gpg")
            .arg("--homedir")
            .arg(&home)
            .args(["--batch", "--yes", "--quiet", "--pinentry-mode", "loopback"])
            .args(["--passphrase", ""])
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    /// Makes the key of `who`, writes its public part to `<who>.gpg` and
    /// returns its fingerprint.
    fn key(&self, who: &str) -> String {
        let id = format!("{who}@example.invalid");
        self.gpg(who, &["--quick-gen-key", &id, "ed25519", "sign", "never"]);
        let public = self.path(&format!("{who}.gpg"));
        self.gpg(who, &["--output", public.to_str().unwrap(), "--export"]);
        self.gpg(who, &["--with-colons", "--list-keys"])
            .lines()
            .find_map(|line| line.strip_prefix("fpr:"))
            .map(|rest| rest.trim_matches(':').to_owned())
            .unwrap()
    }

    /// Publishes `version` as the newest, with a list that says `listed` and
    /// that `who` signs.
    fn publish(&self, version: &str, listed: &str, who: &str) {
        let site = self.path("site");
        let at = site.join(version);
        std::fs::create_dir_all(at.join("theirs")).unwrap();
        let program = at.join("theirs").join("tool");
        std::fs::write(&program, PROGRAM).unwrap();
        let sha256 = super::super::servers::sha256_file(&program).unwrap();
        let list = at.join(LIST_FILE);
        let text = format!(
            r#"{{"version":"{listed}","platforms":{{"theirs":{{"checksum":"{sha256}","size":1}}}}}}"#
        );
        std::fs::write(&list, text).unwrap();
        self.gpg(who, &["--detach-sign", list.to_str().unwrap()]);
        std::fs::write(site.join(LATEST_FILE), format!("{version}\n")).unwrap();
    }

    fn decl(&self, key: &str, fingerprint: &str) -> ProgramDecl {
        ProgramDecl {
            executable: "tool".to_owned(),
            source: ProgramSource::Signed(Signed {
                url: format!("file://{}", self.path("site").display()),
                key: key.to_owned(),
                fingerprint: fingerprint.to_owned(),
                platforms: [(current_platform(), "theirs".to_owned())].into(),
            }),
        }
    }

    fn install(&self, decl: &ProgramDecl) -> Result<Newest, String> {
        install_newest(&self.path("programs"), &spec(), decl, self.dir.path())
            .map_err(|e| e.to_string())
    }

    fn installed(&self) -> Option<InstalledProgram> {
        read_installed(&self.path("programs"), "harness", "agent")
    }
}

fn spec() -> SidecarSpec {
    SidecarSpec {
        plugin: "harness".to_owned(),
        name: "agent".to_owned(),
        url: String::new(),
        version: "0.1".to_owned(),
        download: true,
    }
}

#[test]
fn the_newest_signed_version_is_installed_and_never_an_older_one() {
    use std::os::unix::fs::PermissionsExt;
    if !needs::available(&[Need::UnixSocket]) {
        return;
    }
    let maker = Maker::new();
    let decl = maker.decl("maker.gpg", &maker.key("maker"));
    maker.publish("1.9.0", "1.9.0", "maker");
    assert!(matches!(maker.install(&decl), Ok(Newest::Installed(_))));
    let program = maker.path("programs/harness/agent/bin/tool");
    assert_eq!(std::fs::read(&program).unwrap(), PROGRAM);
    let mode = std::fs::metadata(&program).unwrap().permissions().mode();
    assert_eq!(mode & 0o111, 0o111);
    assert_eq!(maker.install(&decl), Ok(Newest::Kept("1.9.0".to_owned())));

    maker.publish("1.10.0", "1.10.0", "maker");
    assert!(matches!(maker.install(&decl), Ok(Newest::Installed(_))));
    maker.publish("1.9.0", "1.9.0", "maker");
    assert_eq!(maker.install(&decl), Ok(Newest::Kept("1.10.0".to_owned())));
    assert_eq!(maker.installed().unwrap().version, "1.10.0");
}

#[test]
fn only_the_makers_key_counts() {
    if !needs::available(&[Need::UnixSocket]) {
        return;
    }
    let maker = Maker::new();
    let (good, other) = (maker.key("maker"), maker.key("other"));
    maker.publish("1.0.0", "1.0.0", "other");
    // Signed by a key that isn't in the keyring.
    let err = maker.install(&maker.decl("maker.gpg", &good)).unwrap_err();
    assert!(err.contains("gpgv failed"), "{err}");
    // The keyring has another key than the one that was declared.
    let err = maker.install(&maker.decl("other.gpg", &good)).unwrap_err();
    assert!(err.contains("not signed by the maker's key"), "{err}");
    assert_eq!(maker.installed(), None);
    assert!(maker.install(&maker.decl("other.gpg", &other)).is_ok());
}

#[test]
fn a_changed_file_is_refused_and_the_installed_one_stays() {
    if !needs::available(&[Need::UnixSocket]) {
        return;
    }
    let maker = Maker::new();
    let decl = maker.decl("maker.gpg", &maker.key("maker"));
    maker.publish("1.0.0", "1.0.0", "maker");
    maker.install(&decl).unwrap();

    maker.publish("2.0.0", "2.0.0", "maker");
    let program = maker.path("site/2.0.0/theirs/tool");
    std::fs::write(&program, "other").unwrap();
    let err = maker.install(&decl).unwrap_err();
    assert!(err.contains("checksum mismatch"), "{err}");

    std::fs::write(&program, PROGRAM).unwrap();
    let list = maker.path("site/2.0.0/manifest.json");
    let text = std::fs::read_to_string(&list).unwrap();
    std::fs::write(&list, text.replace("\"size\":1", "\"size\":2")).unwrap();
    let err = maker.install(&decl).unwrap_err();
    assert!(err.contains("gpgv failed"), "{err}");
    assert_eq!(maker.installed().unwrap().version, "1.0.0");
}

/// An old list has a good signature, so it must not pass for a new version.
#[test]
fn the_list_of_another_version_is_refused() {
    if !needs::available(&[Need::UnixSocket]) {
        return;
    }
    let maker = Maker::new();
    let decl = maker.decl("maker.gpg", &maker.key("maker"));
    maker.publish("3.0.0", "1.0.0", "maker");
    let err = maker.install(&decl).unwrap_err();
    assert!(err.contains("is the one of \"1.0.0\""), "{err}");
}

#[test]
fn an_expired_or_revoked_key_does_not_count() {
    let valid = "[GNUPG:] VALIDSIG AA 2026-01-01 1 0 4 0 22 10 00 ABCD\n";
    assert!(signed_by(
        &format!("[GNUPG:] GOODSIG 1 me\n{valid}"),
        "abcd"
    ));
    assert!(!signed_by(
        &format!("[GNUPG:] EXPKEYSIG 1 me\n{valid}"),
        "abcd"
    ));
    assert!(!signed_by(
        &format!("[GNUPG:] REVKEYSIG 1 me\n{valid}"),
        "abcd"
    ));
    assert!(!signed_by("[GNUPG:] GOODSIG 1 abcd\n", "abcd"));
}

#[test]
fn a_declaration_is_checked() {
    let maker = Maker::new();
    let good = maker.decl("maker.gpg", &"A".repeat(FINGERPRINT_LEN));
    assert_eq!(good.check(), Ok(()));
    let bad = |change: fn(&mut Signed)| {
        let mut decl = good.clone();
        if let ProgramSource::Signed(signed) = &mut decl.source {
            change(signed);
        }
        decl.check().is_err()
    };
    let mut named = good.clone();
    named.executable = "../tool".to_owned();
    assert!(named.check().is_err());
    assert!(bad(|d| d.url = "http://example.invalid".to_owned()));
    assert!(bad(|d| d.key = "../key.gpg".to_owned()));
    assert!(bad(|d| d.key = "/key.gpg".to_owned()));
    assert!(bad(|d| d.fingerprint = "AAAA".to_owned()));
    assert!(bad(|d| {
        d.platforms.insert("x".to_owned(), "a/b".to_owned());
    }));
}
