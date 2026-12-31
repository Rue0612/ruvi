//! Who gets the place of a service, and who waits. That a service really is
//! gone by then is in `tests/services.rs`.

use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use ruvi_core::sandbox::{Limits, ProjectRoot, ServiceFolders};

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
        limits: Limits::SERVICE,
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

fn row(state: ProjectState) -> Project {
    Project {
        name: "ruvi".to_owned(),
        state,
    }
}

#[test]
fn a_ready_service_is_a_row_with_what_it_says() {
    let (table, _woken) = Table::new().unwrap();
    let Claim::Free(slot, _ends) = claim(&table) else {
        panic!("nobody has it");
    };
    slot.named("ruvi");
    assert_eq!(table.projects(), [], "it takes no connections yet");
    slot.ready();
    assert_eq!(table.projects(), [row(ProjectState::Running)]);
    slot.working(true);
    assert_eq!(table.projects(), [row(ProjectState::Working)]);
    slot.working(false);
    let seen = [row(ProjectState::Working)];
    assert_eq!(table.next_projects(&seen), [row(ProjectState::Idle)]);
    drop(slot);
    assert_eq!(table.projects(), []);
}

#[test]
fn quitting_asks_every_service_to_end_and_starts_none() {
    let (table, _woken) = Table::new().unwrap();
    let Claim::Free(slot, mut ends) = claim(&table) else {
        panic!("nobody has it");
    };
    slot.ready();
    table.quit();
    assert_eq!(ends.read(&mut [0]).unwrap(), 0, "it was asked to end");
    assert!(!table.has_quit(), "it is still there");
    drop(slot);
    assert!(table.has_quit());
    assert!(matches!(claim(&table), Claim::Quitting));
}
