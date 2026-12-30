//! The rule behind these tests: a file is where it was or whole in the trash,
//! never in neither place.

use std::os::unix::fs::{PermissionsExt as _, symlink};

use tempfile::{TempDir, tempdir, tempdir_in};

use super::*;
use crate::needs::{Need, available};

const TEXT: &str = "the only copy";
const DATE: &str = "2026-12-28T13:30:00";

struct Rig {
    _dir: TempDir,
    /// Without links, as the info files say it.
    root: PathBuf,
    home: PathBuf,
}

impl Rig {
    fn new() -> Self {
        let dir = tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let home = root.join("data/Trash");
        Self {
            _dir: dir,
            root,
            home,
        }
    }

    fn file(&self, name: impl AsRef<Path>) -> PathBuf {
        let path = self.root.join(name);
        fs::write(&path, TEXT).unwrap();
        path
    }

    fn in_trash(&self, name: impl AsRef<Path>) -> PathBuf {
        self.home.join("files").join(name)
    }

    fn info(&self, name: &str) -> String {
        read(self.home.join("info").join(format!("{name}.trashinfo")))
    }

    fn assert_trash_is_empty(&self) {
        assert_eq!(names(&self.home.join("files")), [""; 0]);
        assert_eq!(names(&self.home.join("info")), [""; 0]);
    }
}

fn read(path: impl AsRef<Path>) -> String {
    fs::read_to_string(path).unwrap()
}

fn names(folder: &Path) -> Vec<String> {
    let entries = fs::read_dir(folder).unwrap();
    let name = |entry: io::Result<fs::DirEntry>| entry.unwrap().file_name();
    let mut names: Vec<_> = entries
        .map(|entry| name(entry).to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn mode(path: &Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o7777
}

#[test]
fn a_file_moves_whole_with_its_origin_and_date() {
    let rig = Rig::new();
    let path = rig.file("a b%ç.txt");
    trash_with(&path, &rig.home).unwrap();

    assert!(!path.exists());
    assert_eq!(read(rig.in_trash("a b%ç.txt")), TEXT);
    let info = rig.info("a b%ç.txt");
    let lines: Vec<&str> = info.lines().collect();
    let origin = format!("Path={}/a%20b%25%C3%A7.txt", rig.root.display());
    assert_eq!(lines[..2], ["[Trash Info]", origin.as_str()]);
    let date = lines[2].strip_prefix("DeletionDate=").unwrap();
    assert_eq!((lines.len(), date.len()), (3, DATE_SHAPE.len()));
    assert_eq!(mode(&rig.home.join("files")), PRIVATE_FOLDER);
    assert_eq!(
        mode(&rig.home.join("info/a b%ç.txt.trashinfo")),
        PRIVATE_FILE
    );
}

#[test]
fn a_folder_moves_with_everything_in_it() {
    let rig = Rig::new();
    fs::create_dir_all(rig.root.join("src/deep")).unwrap();
    rig.file("src/deep/main.rs");
    trash_with(&rig.root.join("src/"), &rig.home).unwrap();
    assert!(!rig.root.join("src").exists());
    assert_eq!(read(rig.in_trash("src/deep/main.rs")), TEXT);
}

#[test]
fn a_link_goes_and_its_target_stays() {
    let rig = Rig::new();
    let target = rig.file("target.txt");
    for (name, to) in [
        ("file", target.as_path()),
        ("folder", &rig.root),
        ("broken", Path::new("gone")),
    ] {
        let link = rig.root.join(name);
        symlink(to, &link).unwrap();
        trash_with(&link, &rig.home).unwrap();
        assert!(link.symlink_metadata().is_err());
        assert_eq!(fs::read_link(rig.in_trash(name)).unwrap(), to);
        assert!(rig.info(name).contains(&format!("/{name}\n")));
    }
    assert_eq!(read(target), TEXT);
}

#[test]
fn a_folder_reached_through_a_link_is_recorded_by_its_real_path() {
    let rig = Rig::new();
    fs::create_dir(rig.root.join("real")).unwrap();
    rig.file("real/a.txt");
    symlink("real", rig.root.join("alias")).unwrap();
    trash_with(&rig.root.join("alias/a.txt"), &rig.home).unwrap();
    assert!(rig.info("a.txt").contains("/real/a.txt\n"));
}

#[test]
fn a_name_that_is_not_utf8_keeps_its_bytes() {
    let rig = Rig::new();
    let name = OsStr::from_bytes(b"caf\xe9");
    let path = rig.file(name);
    trash_with(&path, &rig.home).unwrap();
    assert_eq!(read(rig.in_trash(name)), TEXT);
    let info = info_text(&path, DATE);
    assert!(info.contains("/caf%E9\n"), "{info}");
}

#[test]
fn files_with_the_same_name_all_stay_in_the_trash() {
    let rig = Rig::new();
    for text in ["one", "two", "three"] {
        fs::write(rig.root.join("a"), text).unwrap();
        trash_with(&rig.root.join("a"), &rig.home).unwrap();
    }
    let texts = ["a", "a.2", "a.3"].map(|name| read(rig.in_trash(name)));
    assert_eq!(texts, ["one", "two", "three"]);
    assert_eq!(names(&rig.home.join("info")).len(), 3);
}

/// Another program can leave a file in the trash without its info file.
#[test]
fn what_is_in_the_trash_without_an_info_file_is_never_replaced() {
    let rig = Rig::new();
    fs::create_dir_all(rig.home.join("files/folder")).unwrap();
    fs::write(rig.in_trash("a"), "older").unwrap();
    fs::create_dir(rig.root.join("folder")).unwrap();
    trash_with(&rig.file("a"), &rig.home).unwrap();
    trash_with(&rig.root.join("folder"), &rig.home).unwrap();
    assert_eq!(read(rig.in_trash("a")), "older");
    assert_eq!(read(rig.in_trash("a.2")), TEXT);
    assert_eq!(
        names(&rig.home.join("files")),
        ["a", "a.2", "folder", "folder.2"]
    );
    assert_eq!(
        names(&rig.home.join("info")),
        ["a.2.trashinfo", "folder.2.trashinfo"]
    );
}

#[test]
fn the_longest_name_still_fits() {
    let rig = Rig::new();
    let name = "é".repeat(127);
    for _ in 0..2 {
        trash_with(&rig.file(&name), &rig.home).unwrap();
    }
    let kept = names(&rig.home.join("files"));
    assert_eq!(kept, [format!("{}.2", "é".repeat(121)), "é".repeat(122)]);
    let whole = "%C3%A9".repeat(127);
    assert!(rig.info(&kept[0]).contains(&whole));
}

#[test]
fn a_path_without_a_name_or_a_file_is_refused() {
    let rig = Rig::new();
    let inside = rig.root.join("folder");
    fs::create_dir(&inside).unwrap();
    let refused = |path: &Path| trash_with(path, &rig.home).unwrap_err();
    assert!(matches!(refused(&inside.join("..")), TrashError::NoName));
    assert!(matches!(refused(Path::new("/")), TrashError::NoName));
    assert!(matches!(
        refused(&rig.root.join("no")),
        TrashError::Missing(_)
    ));
    assert!(inside.exists());
}

/// The system refuses the move itself: a folder can't go into itself.
#[test]
fn a_failed_move_leaves_the_file_and_an_unchanged_trash() {
    let rig = Rig::new();
    fs::create_dir(rig.root.join("data")).unwrap();
    let err = trash_with(&rig.root.join("data"), &rig.home).unwrap_err();
    assert!(matches!(err, TrashError::Move(_)), "{err}");
    assert!(rig.home.exists());
    rig.assert_trash_is_empty();
}

#[test]
fn a_file_stays_when_the_trash_folder_cannot_be_made() {
    let rig = Rig::new();
    let path = rig.file("a");
    fs::write(rig.root.join("data"), "a file").unwrap();
    let err = trash_with(&path, &rig.home).unwrap_err();
    assert!(matches!(err, TrashError::Folder(_)), "{err}");
    assert_eq!(read(path), TEXT);
}

/// The folder of the file is swapped for a link after Ruvi looked at it.
#[test]
fn a_swapped_folder_does_not_lead_to_another_file() {
    let rig = Rig::new();
    for folder in ["project", "secret"] {
        fs::create_dir(rig.root.join(folder)).unwrap();
        fs::write(rig.root.join(folder).join("a"), folder).unwrap();
    }
    let source = Source::find(&rig.root.join("project/a")).unwrap();
    fs::rename(rig.root.join("project"), rig.root.join("moved")).unwrap();
    symlink("secret", rig.root.join("project")).unwrap();
    let trash = Trash::in_home(&rig.home).unwrap();
    trash.take(&source, &source.path, DATE).unwrap();
    assert_eq!(read(rig.in_trash("a")), "project");
    assert_eq!(read(rig.root.join("secret/a")), "secret");
}

#[test]
fn a_file_on_another_disk_goes_to_the_trash_of_that_disk() {
    if !available(&[Need::OtherDisk]) {
        return;
    }
    let rig = Rig::new();
    let shm = Path::new("/dev/shm");
    let other = tempdir_in(shm).unwrap();
    let path = other.path().join("a");
    fs::write(&path, TEXT).unwrap();
    // No other program has a file with this name in the real trash there.
    let name = other.path().file_name().unwrap();
    let unique = other.path().join(name);
    fs::rename(&path, &unique).unwrap();
    trash_with(&unique, &rig.home).unwrap();

    assert!(!unique.exists());
    rig.assert_trash_is_empty();
    let user = rustix::process::geteuid().as_raw();
    let trash = shm.join(format!(".Trash-{user}"));
    let mut info_name = name.to_owned();
    info_name.push(INFO_ENDING);
    let (moved, info) = (
        trash.join("files").join(name),
        trash.join("info").join(info_name),
    );
    let (text, origin) = (read(&moved), read(&info));
    fs::remove_file(moved).unwrap();
    fs::remove_file(info).unwrap();
    // Only what this test made: each stays if something else is in it.
    for folder in [trash.join("files"), trash.join("info"), trash] {
        let _ = fs::remove_dir(folder);
    }
    assert_eq!(text, TEXT);
    let name = name.to_str().unwrap();
    assert!(
        origin.contains(&format!("\nPath={name}/{name}\n")),
        "{origin}"
    );
}

#[test]
fn a_shared_trash_is_used_only_when_it_is_safe() {
    let rig = Rig::new();
    let user = rustix::process::geteuid().as_raw();
    let shared = rig.root.join(".Trash");
    fs::create_dir(&shared).unwrap();
    let made = |path: &str| {
        rig.root
            .join(path.replace("USER", &user.to_string()))
            .exists()
    };

    fs::set_permissions(&shared, fs::Permissions::from_mode(0o777)).unwrap();
    Trash::on_disk(&rig.root).unwrap();
    assert!(!made(".Trash/USER") && made(".Trash-USER/info"));

    fs::set_permissions(&shared, fs::Permissions::from_mode(0o1777)).unwrap();
    Trash::on_disk(&rig.root).unwrap();
    assert!(made(".Trash/USER/files"));
}

/// Someone else could put it there to get the user's files.
#[test]
fn a_link_in_place_of_a_disks_trash_is_refused() {
    let rig = Rig::new();
    let user = rustix::process::geteuid().as_raw();
    fs::create_dir(rig.root.join("theirs")).unwrap();
    symlink("theirs", rig.root.join(format!(".Trash-{user}"))).unwrap();
    assert!(Trash::on_disk(&rig.root).is_err());
    let someone_else = user + 1;
    assert!(Trash::of_user(&rig.root.join("mine"), someone_else).is_err());
}

#[test]
fn the_home_trash_follows_the_specification() {
    let var = |text: &str| Some(OsString::from(text));
    let trash = |data, home| home_trash(data, home);
    assert_eq!(trash(var("/data"), var("/me")), Some("/data/Trash".into()));
    let default = Some(PathBuf::from("/me/.local/share/Trash"));
    assert_eq!(trash(None, var("/me")), default);
    assert_eq!(trash(var(""), var("/me")), default);
    assert_eq!(trash(var("relative"), var("/me")), default);
    assert_eq!(trash(None, None), None);
}

/// Why: the user waits for the date, and it comes from a program.
#[test]
fn a_date_that_does_not_come_in_time_is_an_error() {
    let date = |script: &str, limit: Duration| {
        let mut program = Command::new("sh");
        program.args(["-c", script]);
        date_from(program, Instant::now() + limit)
    };
    let long = Duration::from_secs(20);
    let start = Instant::now();
    let err = date("sleep 60", Duration::from_millis(200)).unwrap_err();
    assert!(err.to_string().contains("`date`"), "{err}");
    assert!(start.elapsed() < long);

    assert_eq!(date(&format!("echo {DATE}"), long).unwrap(), DATE);
    assert!(date("echo today", long).is_err());
    assert!(date(&format!("echo {DATE}; exit 1"), long).is_err());
}
