//! Who gets the place of a service, and who waits. That a service really is
//! gone by then is in `tests/services.rs`.

use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use ruvi_core::sandbox::{ProjectRoot, ServiceFolders};

use super::*;

const SHORT: Duration = Duration::from_millis(50);

/// What a service gets that may do nothing.
pub(in super::super) fn access() -> ServiceAccess {
    let project = ProjectRoot::new(Path::new("/project"));
    ServiceAccess {
        sign_in: false,
        folders: ServiceFolders::new(Path::new("/data"), &project),
        project,
        git: None,
        granted: Vec::new(),
        sites: std::collections::BTreeSet::new(),
        env: Vec::new(),
        config_file: PathBuf::new(),
        ignore_file: None,
        config: String::new(),
    }
}

fn key() -> Key {
    ("demo".to_owned(), "project".to_owned())
}

fn claim(table: &Arc<Table>) -> Claim {
    table.claim(&key(), "1", &access()).unwrap()
}

#[test]
fn a_place_is_busy_until_its_service_is_ready_and_when_it_ends() {
    let (table, _woken) = Table::new().unwrap();
    let Claim::Free(slot, _ends) = claim(&table) else {
        panic!("nobody has it");
    };
    assert!(matches!(claim(&table), Claim::Busy));
    assert!(!table.settle(&key(), Instant::now() + SHORT));
    slot.ready();
    assert!(matches!(claim(&table), Claim::Runs(false)));
    let other = ServiceAccess {
        config: "other".to_owned(),
        ..access()
    };
    let changed = table.claim(&key(), "1", &other).unwrap();
    assert!(matches!(changed, Claim::Runs(true)));
    slot.ending();
    assert!(matches!(claim(&table), Claim::Busy));
    drop(slot);
    assert!(table.settle(&key(), Instant::now()));
    assert!(matches!(claim(&table), Claim::Free(..)));
}

/// Why: a removal that gave up must neither end in a yes nor block the plugin
/// for ever.
#[test]
fn a_service_that_does_not_end_is_not_held() {
    let (table, _woken) = Table::new().unwrap();
    let Claim::Free(slot, mut ends) = claim(&table) else {
        panic!("nobody has it");
    };
    slot.ready();
    assert!(table.hold("demo", Instant::now() + SHORT).is_none());
    assert_eq!(ends.read(&mut [0]).unwrap(), 0, "it was asked to end");
    assert!(matches!(claim(&table), Claim::Runs(false)));

    drop(slot);
    let first = table.hold("demo", Instant::now()).unwrap();
    let second = table.hold("demo", Instant::now()).unwrap();
    drop(first);
    assert!(matches!(claim(&table), Claim::Held));
    drop(second);
    assert!(matches!(claim(&table), Claim::Free(..)));
}
