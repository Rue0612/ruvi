use tempfile::tempdir;

use super::*;

const DAY: u64 = 24 * 60 * 60;

fn all(days: u64) -> Keep {
    let keep = Some(Duration::from_secs(days * DAY));
    Keep {
        commands: keep,
        search: keep,
        files: keep,
        marks: keep,
        cursors: keep,
        undo: keep,
        breakpoints: keep,
    }
}

fn state() -> PersistentState {
    let mut state = PersistentState::default();
    state.push_command_history("w".to_owned());
    state.push_search_history("secret".to_owned());
    state.record_mru("/a".into());
    state.set_last_cursor(Path::new("/a"), 3, 0);
    state
}

#[test]
fn nothing_kept_removes_both_files() {
    let dir = tempdir().unwrap();
    let paths = PersistencePaths::from_data_dir(dir.path());
    state().save(&paths.state_file).unwrap();
    let disk = Stored::read(&paths);
    let next = disk.keeping(&disk.state, &BTreeSet::new(), &Keep::default(), DAY);
    next.write(&paths, &disk).unwrap();
    assert!(!paths.state_file.exists());
    assert!(!paths.ages_file.exists());
}

#[test]
fn only_the_histories_turned_on_are_written() {
    let keep = Keep {
        search: all(1).search,
        ..Keep::default()
    };
    let next = Stored::default().keeping(&state(), &BTreeSet::new(), &keep, DAY);
    let only_search = PersistentState {
        search_history: vec!["secret".to_owned()],
        ..PersistentState::default()
    };
    assert_eq!(next.state, only_search);
}

#[test]
fn an_entry_expires_after_its_last_use() {
    let first = Stored::default().keeping(&state(), &BTreeSet::new(), &all(30), 0);
    // Loaded and saved again, unused: it keeps its age.
    let later = first.keeping(&first.state, &BTreeSet::new(), &all(30), 29 * DAY);
    assert_eq!(later.state, first.state);
    let gone = later.keeping(&later.state, &BTreeSet::new(), &all(30), 30 * DAY);
    assert_eq!(gone.state, PersistentState::default());
}

#[test]
fn using_an_entry_again_starts_its_time_over() {
    let first = Stored::default().keeping(&state(), &BTreeSet::new(), &all(30), 0);
    let mut typed = first.state.clone();
    typed.push_command_history("q".to_owned());
    typed.push_command_history("w".to_owned());
    let used = BTreeSet::from([PathBuf::from("/a")]);
    let again = first.keeping(&typed, &used, &all(30), 20 * DAY);
    let later = again.keeping(&again.state, &BTreeSet::new(), &all(30), 40 * DAY);
    assert_eq!(later.state.command_history, ["w", "q", "w"]);
    assert_eq!(later.state.mru_files, [PathBuf::from("/a")]);
    assert_eq!(later.state.search_history.len(), 0);
}

#[test]
fn undo_files_are_removed_when_old_or_off() {
    let dir = tempdir().unwrap();
    let undo = dir.path().join("a.undo");
    let other = dir.path().join("notes.txt");
    fs::write(&undo, "x").unwrap();
    fs::write(&other, "x").unwrap();
    let day = Some(Duration::from_secs(DAY));
    prune_files(dir.path(), UNDO_EXTENSION, day, SystemTime::now()).unwrap();
    assert!(undo.exists());
    let tomorrow = SystemTime::now() + Duration::from_secs(2 * DAY);
    prune_files(dir.path(), UNDO_EXTENSION, day, tomorrow).unwrap();
    assert!(!undo.exists());
    fs::write(&undo, "x").unwrap();
    prune_files(dir.path(), UNDO_EXTENSION, None, SystemTime::now()).unwrap();
    assert!(!undo.exists());
    assert!(other.exists());
}
