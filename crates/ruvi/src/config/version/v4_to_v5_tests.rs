//! Loading a file that allowed `network` (decision 0057).

use std::fs;

use ruvi_core::plugin_api::Capability;

use crate::config::RuviConfig;

#[test]
fn network_is_removed_and_the_plugin_keeps_the_rest() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    let old = r#"config_version = 4
[plugin.a]
url = "https://example.com/a"
version = "1"
allow = ["ui", "network"] # mine
config = { allow = ["network"] }
[[plugin.a.projects]]
path = "/work"
allow = ["network", "exec"]
[plugin.b]
url = "https://example.com/b"
version = "1"
projects = [{ path = "/work", allow = ["network"] }]
"#;
    fs::write(&path, old).unwrap();
    let (config, message) = RuviConfig::load_from_path(&path);
    assert!(message.unwrap().contains("migrated to config_version 5"));
    let (a, b) = (&config.plugin["a"], &config.plugin["b"]);
    assert_eq!(a.allow, [Capability::Ui]);
    assert_eq!(a.sites, [], "the user lists them");
    assert_eq!(a.projects[0].allow, Some(vec![Capability::Exec]));
    assert_eq!(b.projects[0].allow, Some(Vec::new()));
    let own = a.config["allow"].as_array().unwrap();
    assert_eq!(own.len(), 1, "the plugin's own options stay");
    let written = fs::read_to_string(&path).unwrap();
    assert!(written.contains("# mine"), "{written}");
}
