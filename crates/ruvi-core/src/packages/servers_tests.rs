use super::*;

use std::process::{Command, Stdio};

use sha2::{Digest, Sha256};

use crate::path_util::{find_program_in_path, is_executable};

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

const PLATFORM: &str = "x86_64-testos";

/// A catalog with one server `fake` whose download for [`PLATFORM`] is `file`.
fn catalog_for(file: &Path, archive: &str, bin: &str) -> ServerCatalog {
    let sha = sha256_hex(&std::fs::read(file).unwrap());
    ServerCatalog::from_toml(&format!(
        r#"
[[server]]
name = "fake"
languages = ["rust"]
command = ["fake-ls", "--stdio"]
version = "1.2.3"
[server.download.{PLATFORM}]
url = "file://{}"
sha256 = "{sha}"
archive = "{archive}"
bin = "{bin}"
"#,
        file.display()
    ))
    .unwrap()
}

fn has(tool: &str) -> bool {
    Command::new(tool)
        .arg("--help")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok()
}

#[test]
fn builtin_catalog_has_rues_servers_with_valid_downloads() {
    let catalog = ServerCatalog::builtin();
    let names: Vec<&str> = catalog.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(
        names,
        ["clangd", "jsonls", "lua_ls", "rust_analyzer", "taplo"]
    );
    assert!(
        catalog
            .get("clangd")
            .unwrap()
            .languages
            .iter()
            .any(|l| l == "cpp")
    );
    let rust_analyzer = catalog.get("rust_analyzer").unwrap();
    assert!(rust_analyzer.languages.iter().any(|l| l == "rust"));
    assert_eq!(rust_analyzer.program(), "rust-analyzer");
    let jsonls = catalog.get("jsonls").unwrap();
    assert_eq!(jsonls.args(), ["--stdio"]);
    assert_eq!(
        jsonls.init_options.as_ref().unwrap()["provideFormatter"],
        toml::Value::Boolean(true)
    );
    let lua = catalog.get("lua_ls").unwrap().settings.as_ref().unwrap();
    assert_eq!(
        lua["Lua"]["workspace"]["checkThirdParty"],
        toml::Value::Boolean(false)
    );
    for spec in catalog.iter() {
        // jsonls has no release or crate: Ruvi tells the user how to install it.
        if spec.name != "jsonls" {
            assert!(spec.installable_on("x86_64-linux"), "{}", spec.name);
        }
        for download in spec.download.values() {
            assert!(download.url.starts_with("https://"), "{}", download.url);
        }
    }
}

#[test]
fn rejects_unsafe_catalog_entries() {
    let entry = |extra: &str| {
        format!("[[server]]\nname = \"x\"\ncommand = [\"x\"]\nversion = \"1\"\n{extra}")
    };
    let download = |url: &str, sha: &str, bin: &str| {
        entry(&format!(
            "[server.download.x86_64-linux]\nurl = \"{url}\"\nsha256 = \"{sha}\"\nbin = \"{bin}\"\n"
        ))
    };
    let good_sha = "a".repeat(64);
    assert!(ServerCatalog::from_toml(&download("https://e.invalid/x", &good_sha, "bin/x")).is_ok());
    for bad in [
        download("http://e.invalid/x", &good_sha, "x"),
        download("https://e.invalid/x", "abc", "x"),
        download("https://e.invalid/x", &good_sha, "../x"),
        download("https://e.invalid/x", &good_sha, "/usr/bin/x"),
        entry("[server.cargo]\ncrate = \"--evil\"\nversion = \"1\"\n"),
        "[[server]]\nname = \"a b\"\ncommand = [\"x\"]\nversion = \"1\"\n".into(),
        "[[server]]\nname = \"-foo\"\ncommand = [\"x\"]\nversion = \"1\"\n".into(),
        "[[server]]\nname = \"a.b\"\ncommand = [\"x\"]\nversion = \"1\"\n".into(),
        "[[server]]\nname = \"x\"\ncommand = []\nversion = \"1\"\n".into(),
        entry("unknown = 1\n"),
    ] {
        assert!(
            matches!(
                ServerCatalog::from_toml(&bad),
                Err(PackageError::Catalog(_))
            ),
            "{bad}"
        );
    }
}

#[test]
fn user_entries_override_builtin_ones() {
    let mut catalog = ServerCatalog::builtin();
    catalog.merge(
        ServerCatalog::from_toml(
            "[[server]]\nname = \"taplo\"\ncommand = [\"my-taplo\"]\nversion = \"9\"\n",
        )
        .unwrap(),
    );
    assert_eq!(catalog.get("taplo").unwrap().program(), "my-taplo");
    assert!(catalog.get("clangd").is_some());
}

#[cfg(unix)]
#[test]
fn installs_every_archive_kind_and_removes() {
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("src");
    std::fs::create_dir_all(src.join("pkg/bin")).unwrap();
    let script = b"#!/bin/sh\necho fake\n";
    std::fs::write(src.join("fake-ls"), script).unwrap();
    std::fs::write(src.join("pkg/bin/fake-ls"), script).unwrap();
    let sh = |program: &str, args: &[&str]| {
        assert!(
            Command::new(program)
                .args(args)
                .current_dir(&src)
                .status()
                .unwrap()
                .success()
        );
    };
    let mut cases = vec![(src.join("fake-ls"), "binary", "fake-ls")];
    if has("gzip") {
        sh("gzip", &["-k", "fake-ls"]);
        cases.push((src.join("fake-ls.gz"), "gz", "fake-ls"));
    }
    if has("tar") {
        sh("tar", &["-czf", "pkg.tar.gz", "-C", "pkg", "bin"]);
        cases.push((src.join("pkg.tar.gz"), "tar.gz", "bin/fake-ls"));
    }
    if has("zip") && has("unzip") {
        sh("zip", &["-qr", "pkg.zip", "pkg"]);
        cases.push((src.join("pkg.zip"), "zip", "pkg/bin/fake-ls"));
    }

    for (file, archive, bin) in cases {
        let servers = tmp.path().join(format!("servers-{archive}"));
        let catalog = catalog_for(&file, archive, bin);
        let manifest = install_server_pinned(&catalog, &servers, "fake", PLATFORM, None).unwrap();
        assert_eq!(manifest.version, "1.2.3");
        assert_eq!(manifest.bin, bin);

        let installed = installed_server_bin(&servers, "fake").unwrap();
        assert_eq!(std::fs::read(&installed).unwrap(), script, "{archive}");
        assert!(is_executable(&installed), "{archive}");
        assert_eq!(installed_servers(&servers), vec![manifest.clone()]);
        let spec = catalog.get("fake").unwrap();
        assert_eq!(
            locate_server(spec, &servers, &[]),
            Some(ServerLocation::Installed(installed))
        );

        // Reinstalling replaces the package and keeps the old one as the
        // previous version; no temporary directories remain.
        install_server_pinned(&catalog, &servers, "fake", PLATFORM, None).unwrap();
        let mut leftovers: Vec<_> = std::fs::read_dir(&servers)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        leftovers.sort();
        assert_eq!(leftovers, [".prev", "fake"], "{archive}");

        assert!(remove_server(&servers, "fake").unwrap());
        assert!(!remove_server(&servers, "fake").unwrap());
        assert_eq!(installed_servers(&servers), [] as [_; 0]);
    }
}

/// The archive holds files that pass the limit only together, all of them
/// holes, so the test itself needs no space. Each one stays small enough for
/// a shell that caps file sizes, such as an agent's sandbox at 256 MiB.
#[cfg(target_os = "linux")]
#[test]
fn an_archive_over_the_limit_keeps_the_installed_version() {
    // Six files of 200 MiB are over the 1024 MiB a package may unpack to.
    const HOLES: usize = 6;
    const HOLE_BYTES: u64 = 200 << 20;
    if !(has("tar") && has("gzip")) {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let servers = tmp.path().join("servers");
    let good = tmp.path().join("fake-ls");
    std::fs::write(&good, b"good").unwrap();
    let catalog = catalog_for(&good, "binary", "fake-ls");
    install_server_pinned(&catalog, &servers, "fake", PLATFORM, None).unwrap();

    let holes: Vec<String> = (0..HOLES).map(|n| format!("hole-{n}")).collect();
    for hole in &holes {
        std::fs::File::create(tmp.path().join(hole))
            .and_then(|f| f.set_len(HOLE_BYTES))
            .unwrap();
    }
    let archive = tmp.path().join("pkg.tar.gz");
    let packed = Command::new("tar")
        .args(["--sparse", "-czf", "pkg.tar.gz", "fake-ls"])
        .args(&holes)
        .current_dir(tmp.path())
        .status()
        .unwrap();
    assert!(packed.success());

    let catalog = catalog_for(&archive, "tar.gz", "fake-ls");
    let err = install_server_pinned(&catalog, &servers, "fake", PLATFORM, None).unwrap_err();
    assert!(err.to_string().contains("more than 1024 MiB"), "{err}");
    let installed = installed_server_bin(&servers, "fake").unwrap();
    assert_eq!(std::fs::read(installed).unwrap(), b"good");
    let left: Vec<_> = std::fs::read_dir(&servers).unwrap().collect();
    assert_eq!(left.len(), 1, "no staging directory stays: {left:?}");
}

#[test]
fn checksum_mismatch_installs_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("fake-ls");
    std::fs::write(&file, b"original").unwrap();
    let catalog = catalog_for(&file, "binary", "fake-ls");
    std::fs::write(&file, b"tampered").unwrap();
    let servers = tmp.path().join("servers");
    let err = install_server_pinned(&catalog, &servers, "fake", PLATFORM, None).unwrap_err();
    assert!(err.to_string().contains("checksum mismatch"), "{err}");
    assert_eq!(installed_servers(&servers), [] as [_; 0]);
    assert_eq!(std::fs::read_dir(&servers).unwrap().count(), 0);
}

#[test]
fn unknown_servers_and_platforms_are_reported() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("fake-ls");
    std::fs::write(&file, b"x").unwrap();
    let servers = tmp.path().join("servers");

    let catalog = catalog_for(&file, "binary", "fake-ls");
    let err = install_server_pinned(&catalog, &servers, "fake", "sparc-plan9", None).unwrap_err();
    assert!(matches!(err, PackageError::NotInstallable { .. }), "{err}");
    assert!(err.to_string().contains("system package manager"), "{err}");
    assert!(err.to_string().contains("$PATH"), "{err}");

    let err = install_server_pinned(&catalog, &servers, "nope", PLATFORM, None).unwrap_err();
    assert_eq!(err, PackageError::Unknown("nope".into()));
}

#[cfg(unix)]
#[test]
fn finds_programs_in_extra_paths_before_path() {
    let tmp = tempfile::tempdir().unwrap();
    let bin = tmp.path().join("mason/bin");
    std::fs::create_dir_all(&bin).unwrap();
    let program = bin.join("ruvi-test-fake-ls");
    std::fs::write(&program, b"#!/bin/sh\n").unwrap();
    let path_var = std::env::var_os("PATH");
    assert_eq!(
        find_program_in_path(
            "ruvi-test-fake-ls",
            std::slice::from_ref(&bin),
            path_var.as_deref()
        ),
        None,
        "not executable yet"
    );
    make_executable(&program).unwrap();
    assert_eq!(
        find_program_in_path(
            "ruvi-test-fake-ls",
            std::slice::from_ref(&bin),
            path_var.as_deref()
        ),
        Some(program.clone())
    );
    assert_eq!(
        find_program_in_path("ruvi-test-fake-ls", &[], path_var.as_deref()),
        None
    );
    assert_eq!(
        find_program_in_path(program.to_str().unwrap(), &[], path_var.as_deref()),
        Some(program.clone())
    );
    assert!(find_program_in_path("sh", &[], path_var.as_deref()).is_some());

    let spec = ServerSpec {
        name: "fake".into(),
        command: vec!["ruvi-test-fake-ls".into()],
        ..ServerSpec::default()
    };
    assert_eq!(
        locate_server(&spec, &tmp.path().join("servers"), &[bin]),
        Some(ServerLocation::System(program))
    );
}

#[test]
fn lockfile_entries_are_validated_like_catalog_entries() {
    use crate::packages::lock::{LockedServer, Lockfile};
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("fake-ls");
    std::fs::write(&file, b"#!/bin/sh\n").unwrap();
    let catalog = catalog_for(&file, "binary", "fake-ls");
    let mut locked = LockedServer {
        name: "fake".into(),
        version: "1.2.3".into(),
        download: catalog.get("fake").unwrap().download.clone(),
        cargo: None,
    };
    // A tampered lockfile must not write outside the package directory.
    locked.download.get_mut(PLATFORM).unwrap().bin = "../escaped".into();
    let lock = Lockfile {
        servers: vec![locked],
        ..Lockfile::default()
    };
    let servers_dir = tmp.path().join("servers");
    let err = install_server_pinned(&catalog, &servers_dir, "fake", PLATFORM, Some(&lock));
    assert!(matches!(err, Err(PackageError::Catalog(_))), "{err:?}");
    assert!(!tmp.path().join("escaped").exists());
}

#[test]
fn builtin_catalog_never_uses_npm() {
    let text = include_str!("servers.toml");
    assert!(!text.contains("[server.npm]"));
    let jsonls = ServerCatalog::builtin().get("jsonls").unwrap().clone();
    assert!(!jsonls.installable_on("x86_64-linux"));
    let message = jsonls.missing_message();
    assert!(
        message.contains("vscode-langservers-extracted"),
        "{message}"
    );
    assert!(message.contains("$PATH"), "{message}");
}

#[test]
fn cargo_sources_are_validated() {
    let entry = |extra: &str| {
        format!("[[server]]\nname = \"x\"\ncommand = [\"x\"]\nversion = \"1\"\n{extra}")
    };
    let good =
        entry("[server.cargo]\ncrate = \"x-cli\"\nversion = \"1.2.3\"\nfeatures = [\"lsp\"]\n");
    let catalog = ServerCatalog::from_toml(&good).unwrap();
    assert!(catalog.get("x").unwrap().installable_on("any-platform"));
    for bad in [
        entry("[server.cargo]\ncrate = \"--git\"\nversion = \"1\"\n"),
        entry("[server.cargo]\ncrate = \"x\"\nversion = \"1\"\nfeatures = [\"--evil\"]\n"),
        entry("[server.system]\npacman = \"-x\"\n"),
    ] {
        assert!(ServerCatalog::from_toml(&bad).is_err(), "{bad}");
    }
}

#[test]
fn system_hints_list_known_managers() {
    let catalog = ServerCatalog::from_toml(
        "[[server]]\nname = \"x\"\ncommand = [\"xls\"]\nversion = \"1\"\n\
         [server.system]\nwinget = \"Pkg.X\"\nunknown-pm = \"x\"\n",
    )
    .unwrap();
    let message = catalog.get("x").unwrap().missing_message();
    assert!(message.contains("winget install Pkg.X"), "{message}");
    assert!(!message.contains("unknown-pm"), "{message}");
}

#[test]
fn read_server_manifest_rejects_leading_hyphen_and_dot_names() {
    let tmp = tempfile::tempdir().unwrap();
    for bad in ["-foo", "a.b"] {
        let dir = tmp.path().join(bad);
        std::fs::create_dir_all(&dir).unwrap();
        let manifest = ServerManifest {
            name: bad.into(),
            version: "1.0.0".into(),
            bin: "bin".into(),
            download: BTreeMap::new(),
            cargo: None,
        };
        std::fs::write(
            dir.join(SERVER_MANIFEST),
            toml::to_string(&manifest).unwrap(),
        )
        .unwrap();
        assert!(read_server_manifest(tmp.path(), bad).is_none(), "{bad}");
    }
    assert!(read_server_manifest(tmp.path(), ".").is_none());
    assert!(read_server_manifest(tmp.path(), "..").is_none());
}
