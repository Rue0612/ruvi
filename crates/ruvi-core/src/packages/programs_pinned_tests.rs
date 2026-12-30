//! Programs a sidecar pins (decision 0084), from archives in a local
//! directory through `file://`. They need `tar` and `gzip`, but no network.

use std::process::Command;

use crate::packages::programs::{
    InstalledProgram, Newest, ProgramDecl, install_newest, read_installed,
};
use crate::packages::servers::{current_platform, sha256_file};
use crate::packages::sidecars::SidecarSpec;

const PROGRAM: &[u8] = b"#!/bin/sh\necho program\n";

struct Site {
    dir: tempfile::TempDir,
}

impl Site {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
        }
    }

    /// Makes `<version>.tar.gz` with `content` as `theirs`, and returns what a
    /// sidecar that pins it declares.
    fn publish(&self, version: &str, content: &[u8]) -> ProgramDecl {
        let from = self.dir.path().join(version);
        std::fs::create_dir_all(&from).unwrap();
        std::fs::write(from.join("theirs"), content).unwrap();
        let archive = self.dir.path().join(format!("{version}.tar.gz"));
        let made = Command::new("tar")
            .arg("-czf")
            .arg(&archive)
            .arg("-C")
            .arg(&from)
            .arg("theirs")
            .status()
            .unwrap();
        assert!(made.success());
        self.decl(version, "theirs")
    }

    fn decl(&self, version: &str, member: &str) -> ProgramDecl {
        let archive = self.dir.path().join(format!("{version}.tar.gz"));
        toml::from_str(&format!(
            "executable = \"tool\"\nversion = \"{version}\"\n\
             [downloads.{}]\nurl = \"file://{}\"\nsha256 = \"{}\"\nmember = \"{member}\"\n",
            current_platform(),
            archive.display(),
            sha256_file(&archive).unwrap(),
        ))
        .unwrap()
    }

    fn install(&self, decl: &ProgramDecl) -> Result<Newest, String> {
        let spec = SidecarSpec {
            plugin: "harness".to_owned(),
            name: "agent".to_owned(),
            url: String::new(),
            version: "0.1".to_owned(),
            download: true,
        };
        let root = self.dir.path().join("programs");
        install_newest(&root, &spec, decl, self.dir.path()).map_err(|e| e.to_string())
    }

    fn installed(&self) -> Option<InstalledProgram> {
        read_installed(&self.dir.path().join("programs"), "harness", "agent")
    }

    fn program(&self) -> Vec<u8> {
        std::fs::read(self.dir.path().join("programs/harness/agent/bin/tool")).unwrap()
    }
}

#[test]
fn the_pinned_version_is_installed_even_when_it_is_older() {
    use std::os::unix::fs::PermissionsExt;
    let site = Site::new();
    let new = site.publish("2.0.0", PROGRAM);
    assert!(matches!(site.install(&new), Ok(Newest::Installed(_))));
    assert_eq!(site.program(), PROGRAM);
    let program = site.dir.path().join("programs/harness/agent/bin/tool");
    let mode = std::fs::metadata(program).unwrap().permissions().mode();
    assert_eq!(mode & 0o111, 0o111);
    assert_eq!(site.install(&new), Ok(Newest::Kept("2.0.0".to_owned())));

    // The driver's release decides, also when it goes back.
    let old = site.publish("1.0.0", b"old");
    assert!(matches!(site.install(&old), Ok(Newest::Installed(_))));
    assert_eq!(site.program(), b"old");
    assert_eq!(site.installed().unwrap().version, "1.0.0");
}

#[test]
fn an_archive_other_than_the_pinned_one_is_refused() {
    let site = Site::new();
    let first = site.publish("1.0.0", PROGRAM);
    site.install(&first).unwrap();

    let second = site.publish("2.0.0", PROGRAM);
    // What the server sends changes after the driver pinned it.
    site.publish("2.0.0", b"other");
    let err = site.install(&second).unwrap_err();
    assert!(err.contains("checksum mismatch"), "{err}");
    assert_eq!(site.installed().unwrap().version, "1.0.0");
    assert_eq!(site.program(), PROGRAM);
}

#[test]
fn a_file_missing_from_the_archive_or_empty_is_refused() {
    let site = Site::new();
    site.publish("1.0.0", PROGRAM);
    let err = site.install(&site.decl("1.0.0", "absent")).unwrap_err();
    assert!(err.contains("tar failed"), "{err}");
    let empty = site.publish("2.0.0", b"");
    let err = site.install(&empty).unwrap_err();
    assert!(err.contains("is empty"), "{err}");
    assert_eq!(site.installed(), None);
}

#[test]
fn a_pinned_declaration_is_checked() {
    let good = format!(
        "executable = \"tool\"\nversion = \"1.0.0\"\n[downloads.x]\n\
         url = \"https://example.invalid/a.tar.gz\"\nsha256 = \"{}\"\nmember = \"tool\"\n",
        "a".repeat(64)
    );
    let parse = |text: &str| toml::from_str::<ProgramDecl>(text);
    assert_eq!(parse(&good).unwrap().check(), Ok(()));
    for (from, to) in [
        ("\"1.0.0\"", "\"newest\""),
        ("https://", "http://"),
        (".tar.gz", ".zip"),
        ("aaaa\"", "\""),
        ("member = \"tool\"", "member = \"../tool\""),
        ("member = \"tool\"", "member = \"--checkpoint=1\""),
        ("executable = \"tool\"", "executable = \"a/b\""),
    ] {
        let bad = good.replace(from, to);
        assert!(parse(&bad).unwrap().check().is_err(), "{to}");
    }
    // Signed or pinned, never a mix or neither.
    let mixed = good.replace("[downloads.x]", "key = \"k.gpg\"\n[downloads.x]");
    assert!(parse(&mixed).is_err());
    assert!(parse("executable = \"tool\"\n").is_err());
}
