//! Loading a file that allowed `git-write` (decision 0072).

use std::fs;

use ruvi_core::plugin_api::Capability;

use crate::config::RuviConfig;

#[test]
fn git_write_is_removed_and_the_plugin_keeps_the_rest() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    let old = r#"config_version = 5
[plugin.a]
url = "https://example.com/a"
version = "1"
allow = ["ui", "git-write"] # mine
config = { allow = ["git-write"] }
[[plugin.a.projects]]
path = "/work"
allow = ["git-write", "exec"]
[plugin.b]
url = "https://example.com/b"
version = "1"
projects = [{ path = "/work", allow = ["git-write"], service = { allow = ["git-write"] } }]
[plugin.b.service]
allow = ["exec", "git-write"]
"#;
    fs::write(&path, old).unwrap();
    let (config, message) = RuviConfig::load_from_path(&path);
    assert!(message.unwrap().contains("migrated to config_version 6"));
    let (a, b) = (&config.plugin["a"], &config.plugin["b"]);
    assert_eq!(a.allow, [Capability::Ui]);
    assert_eq!(a.projects[0].allow, Some(vec![Capability::Exec]));
    assert_eq!(b.projects[0].allow, Some(Vec::new()));
    let service = b.service.as_ref().unwrap();
    assert_eq!(service.allow, [Capability::Exec]);
    let service = b.projects[0].service.as_ref().unwrap();
    assert_eq!(service.allow, []);
    let own = a.config["allow"].as_array().unwrap();
    assert_eq!(own.len(), 1, "the plugin's own options stay");
    let written = fs::read_to_string(&path).unwrap();
    assert!(written.contains("# mine"), "{written}");
}

/// A current file isn't changed, so the user has to do it.
#[test]
fn a_current_file_with_git_write_says_what_to_do() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    let text = "config_version = 6\nnumber = false\n[plugin.a]\n\
         url = \"https://example.com/a\"\nversion = \"1\"\nallow = [\n\"ui\",\n\"git-write\"]\n";
    fs::write(&path, text).unwrap();
    let (config, message) = RuviConfig::load_from_path(&path);
    let message = message.unwrap();
    assert!(message.starts_with("config.toml:8:"), "{message}");
    assert!(
        message.contains("`git-write` no longer exists"),
        "{message}"
    );
    assert!(message.contains("Take it out of the list"), "{message}");
    assert!(config.plugin.is_empty());
    assert!(!config.number, "the rest applies");
    assert_eq!(fs::read_to_string(&path).unwrap(), text);
}
