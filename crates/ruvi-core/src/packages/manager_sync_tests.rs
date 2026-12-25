//! Which packages a sync says it is installing.

use super::*;
use crate::packages::manager::Dirs;
use crate::packages::{Catalog, servers::ServerCatalog};

const CATALOG: &str = r#"
[[server]]
name = "by-hand"
command = ["ruvi-test-no-such-server"]
version = "1.0.0"

[[server]]
name = "broken"
command = ["ruvi-test-no-such-server"]
version = "1.0.0"
[server.download.testos]
url = "file:///ruvi-test-no-such-file"
sha256 = "0000000000000000000000000000000000000000000000000000000000000000"
archive = "binary"
bin = "broken"
"#;

/// Ruvi can't install a server with no build for it: every start would
/// otherwise show an install that never happens.
#[test]
fn a_server_ruvi_cannot_install_reports_no_progress() {
    let tmp = tempfile::tempdir().unwrap();
    let dirs = Dirs {
        grammars: tmp.path().join("grammars"),
        servers: tmp.path().join("servers"),
        plugins: tmp.path().join("plugins"),
        lock_file: tmp.path().join("packages.lock"),
        guard: tmp.path().join("guard"),
    };
    let (grammars, servers) = (
        Catalog::default(),
        ServerCatalog::from_toml(CATALOG).unwrap(),
    );
    let manager =
        Manager::open_for(&dirs, &grammars, &servers, false, "testos".to_owned()).unwrap();
    let wanted = Wanted {
        servers: vec!["by-hand".into(), "broken".into()],
        ..Wanted::default()
    };
    let mut announced = Vec::new();
    let report = manager
        .sync_with_progress(&wanted, |_, name| announced.push(name.to_owned()))
        .unwrap();
    assert_eq!(announced, ["broken"]);
    assert_eq!(report.missing().count(), 1);
    assert!(report.failed());
}
