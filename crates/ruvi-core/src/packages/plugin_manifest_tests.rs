use super::*;

const GOOD: &str = r#"
[plugin]
name = "store"
version = "0.1.0"
protocol = 1
description = "A friendlier package store"

[run]
command = ["target/release/ruvi-store"]

[release]
assets = { x86_64-linux = "ruvi-store-x86_64-linux", aarch64-macos = "ruvi-store-aarch64-macos.gz" }

[activation]
commands = [{ name = "Store", desc = "Open the package store" }]
keys = [{ mode = "n", lhs = "<leader>ps", command = "Store", desc = "Package store" }]

[permissions]
request = ["ui", "packages-read", "packages-write"]
"#;

fn err(text: &str) -> String {
    PluginManifestFile::parse(text, "store")
        .unwrap_err()
        .to_string()
}

#[test]
fn parses_the_documented_example() {
    let m = PluginManifestFile::parse(GOOD, "store").unwrap();
    assert_eq!(m.run.command, ["target/release/ruvi-store"]);
    assert_eq!(
        m.permissions.request,
        [
            Capability::Ui,
            Capability::PackagesRead,
            Capability::PackagesWrite
        ]
    );
    assert!(m.has_activation());
    assert!(!m.activation.startup);
}

#[test]
fn rejects_another_name_or_protocol() {
    assert!(
        err(&GOOD.replace("name = \"store\"", "name = \"other\"")).contains("expected `store`")
    );
    assert!(err(&GOOD.replace("protocol = 1", "protocol = 2")).contains("speaks 1"));
}

#[test]
fn programs_stay_inside_the_plugin() {
    for bad in ["/usr/bin/sh", "../escape", "bin/../../x"] {
        let text = GOOD.replace("target/release/ruvi-store", bad);
        assert!(err(&text).contains("relative path"), "{bad}");
    }
    // A script plugin has no [release] and may use a program from `$PATH`.
    let script = GOOD
        .lines()
        .filter(|l| !l.starts_with("[release]") && !l.starts_with("assets"))
        .collect::<Vec<_>>()
        .join("\n");
    let path_lookup = script.replace("target/release/ruvi-store", "python3\", \"main.py");
    assert!(PluginManifestFile::parse(&path_lookup, "store").is_ok());
    let empty = GOOD.replace("[\"target/release/ruvi-store\"]", "[]");
    assert!(err(&empty).contains("must name a program"));
}

#[test]
fn rejects_unknown_capabilities_events_and_fields() {
    assert!(err(&GOOD.replace("\"packages-write\"", "\"root\"")).contains("invalid"));
    let ev = GOOD.replace("[activation]", "[activation]\nevents = [\"BufEnter\"]");
    assert!(err(&ev).contains("event `BufEnter`"));
    assert!(err(&GOOD.replace("[run]", "[run]\nshell = true")).contains("unknown field"));
}

#[test]
fn sites_are_listed_beside_the_capabilities() {
    let with = |sites: &str| GOOD.replace("[permissions]", &format!("[permissions]\n{sites}"));
    let manifest = PluginManifestFile::parse(&with("sites = [\"api.example.com\"]"), "store");
    let sites = manifest.unwrap().permissions.sites;
    assert_eq!(sites, ["api.example.com".parse().unwrap()]);
    assert!(err(&with("sites = [\"*.example.com\"]")).contains("`*.example.com`"));
    assert!(err(&GOOD.replace("\"ui\"", "\"network\"")).contains("network"));
}

#[test]
fn a_manifest_with_a_removed_capability_says_so() {
    let message = err(&GOOD.replace("\"ui\"", "\"git-write\""));
    assert!(
        message.contains("`git-write` no longer exists"),
        "{message}"
    );
    assert!(message.contains("newer version"), "{message}");
}

/// The downloaded executable goes where `run.command` points, so a
/// release needs a path there, and asset names can never be paths.
#[test]
fn releases_need_a_command_path_and_plain_asset_names() {
    let m = PluginManifestFile::parse(GOOD, "store").unwrap();
    let assets = &m.release.unwrap().assets;
    assert_eq!(assets["x86_64-linux"], "ruvi-store-x86_64-linux");
    let lookup = GOOD.replace("target/release/ruvi-store", "ruvi-store");
    assert!(err(&lookup).contains("path inside the plugin"));
    for bad in ["../x", "a/b", ".hidden", "SHA256SUMS", ""] {
        let text = GOOD.replace("ruvi-store-x86_64-linux", bad);
        assert!(err(&text).contains("release.assets"), "{bad}");
    }
    assert!(err(&GOOD.replace("x86_64-linux =", "\"x86/64\" =")).contains("platform"));
    let none = GOOD.replace(
        "assets = { x86_64-linux = \"ruvi-store-x86_64-linux\", aarch64-macos = \"ruvi-store-aarch64-macos.gz\" }",
        "assets = {}",
    );
    assert!(err(&none).contains("at least one platform"));
    let old_build = GOOD.replace("[release]", "build = [\"cargo\"]\n\n[release]");
    assert!(err(&old_build).contains("unknown field"));
}

#[test]
fn keys_must_point_at_declared_commands() {
    assert!(
        err(&GOOD.replace("command = \"Store\"", "command = \"Shop\""))
            .contains("not in activation.commands")
    );
    assert!(err(&GOOD.replace("mode = \"n\"", "mode = \"c\"")).contains("mode `c`"));
}

/// `args` and `complete` drive `:` completion of a command's arguments
/// (`:help plugin-completion`); an arg must be one word so it completes
/// as one.
#[test]
fn command_args_are_single_words() {
    let with_args = GOOD.replace(
        r#"desc = "Open the package store" }"#,
        r#"desc = "Open the package store", complete = true, args = [{ name = "install", desc = "Install a package" }, { name = "list" }] }"#,
    );
    let m = PluginManifestFile::parse(&with_args, "store").unwrap();
    let command = &m.activation.commands[0];
    assert!(command.complete);
    assert_eq!(command.args.len(), 2);
    assert_eq!(command.args[0].name, "install");
    assert_eq!(command.args[1].desc, "");
    for bad in ["", "two words", "tab\there"] {
        let text = GOOD.replace(
            r#"desc = "Open the package store" }"#,
            &format!(r#"desc = "x", args = [{{ name = "{bad}" }}] }}"#),
        );
        assert!(err(&text).contains("not one word"), "{bad}");
    }
}

#[test]
fn command_names_cannot_shadow_builtins() {
    assert!(valid_command_name("Store"));
    assert!(valid_command_name("OpencodeAsk2"));
    for bad in ["store", "w", "", "Store!", "Sto re"] {
        assert!(!valid_command_name(bad), "{bad}");
    }
}

#[test]
fn load_refuses_missing_and_oversized_files() {
    let dir = tempfile::tempdir().unwrap();
    assert!(PluginManifestFile::load(dir.path(), "store").is_err());
    std::fs::write(dir.path().join(MANIFEST_NAME), GOOD).unwrap();
    assert!(PluginManifestFile::load(dir.path(), "store").is_ok());
    let big = "#".repeat(usize::try_from(MAX_MANIFEST_LEN).unwrap() + 1);
    std::fs::write(dir.path().join(MANIFEST_NAME), big).unwrap();
    assert!(
        PluginManifestFile::load(dir.path(), "store")
            .unwrap_err()
            .to_string()
            .contains("larger")
    );
}
