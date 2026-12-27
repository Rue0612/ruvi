//! What `[service]` of `ruvi-plugin.toml` may say.

use super::super::plugin_manifest::PluginManifestFile;
use super::MAX_SERVICE_FILES;
use super::tests::{PLUGIN, manifest};
use crate::plugin_api::Capability;

fn parse_err(text: &str) -> String {
    PluginManifestFile::parse(text, PLUGIN)
        .unwrap_err()
        .to_string()
}

#[test]
fn the_manifest_declares_one_service() {
    let file = PluginManifestFile::parse(&manifest(), PLUGIN).unwrap();
    let service = file.service.unwrap();
    assert_eq!(service.command, ["demo-daemon", "run"]);
    assert_eq!(service.files.len(), 2);

    let second = manifest().replace("[service]\n", "[[service]]\n");
    assert!(parse_err(&second).contains("invalid"));
    let twice = format!("{}\n[service]\ncommand = [\"x\"]\n", manifest());
    assert!(parse_err(&twice).contains("invalid"));
}

#[test]
fn unknown_and_missing_service_fields_are_refused() {
    // Ruvi ends a service and makes its sockets, so it names neither.
    for (field, value) in [("shell", "true"), ("stop", "[]"), ("socket", "\"x\"")] {
        let line = format!("[service]\n{field} = {value}\n");
        let unknown = parse_err(&manifest().replace("[service]\n", &line));
        let expected = format!("unknown field `{field}`");
        assert!(unknown.contains(&expected), "{unknown}");
    }
    let no_command = manifest().replace("command = [\"demo-daemon\", \"run\"]\n", "");
    assert!(parse_err(&no_command).contains("missing field `command`"));
}

#[test]
fn a_service_asks_only_for_what_a_service_can_have() {
    let with = |request: &str| {
        let line = format!("[service]\nrequest = [\"exec\", \"{request}\"]\n");
        manifest().replace("[service]\n", &line)
    };
    let file = PluginManifestFile::parse(&with("project-read"), PLUGIN).unwrap();
    let request = file.service.unwrap().request;
    assert_eq!(request, [Capability::Exec, Capability::ProjectRead]);
    let refused = parse_err(&with("ui"));
    assert!(refused.contains("service.request"), "{refused}");
    assert!(refused.contains("`ui`"), "{refused}");
    let refused = parse_err(&with("git-write"));
    assert!(
        refused.contains("`git-write` no longer exists"),
        "{refused}"
    );
}

/// Nothing outside the declared files can run or be written.
#[test]
fn service_names_never_leave_their_directory() {
    for bad in [
        "../sh", "/bin/sh", "a/b", ".hidden", "..", "", "a\\\\b", "sh",
    ] {
        let command = manifest().replace("[\"demo-daemon\", \"run\"]", &format!("[\"{bad}\"]"));
        assert!(parse_err(&command).contains("service.command"), "{bad}");
    }
    for bad in ["../x", "/tmp/x", "a/b", ".x", "..", ""] {
        let file = manifest().replace("files.demo-helper", &format!("files.\"{bad}\""));
        assert!(parse_err(&file).contains("service.files"), "{bad}");
        let asset = manifest().replace("demo-helper-asset", bad);
        assert!(parse_err(&asset).contains("service.files"), "{bad}");
    }
    let sums = manifest().replace("demo-helper-asset", "SHA256SUMS");
    assert!(parse_err(&sums).contains("service.files"));
    let nul = manifest().replace("\"run\"", "\"a\\u0000b\"");
    assert!(parse_err(&nul).contains("NUL"));
    let empty = manifest().replace("[\"demo-daemon\", \"run\"]", "[]");
    assert!(parse_err(&empty).contains("service.command"));
}

#[test]
fn a_service_has_a_limited_number_of_files() {
    use std::fmt::Write as _;
    let mut text = manifest();
    for i in 0..MAX_SERVICE_FILES {
        write!(text, "\n[service.files.extra-{i}]\nany = \"extra\"\n").unwrap();
    }
    assert!(parse_err(&text).contains("at most"));
}
