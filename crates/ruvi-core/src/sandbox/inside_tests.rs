use std::cell::Cell;
use std::fs;
use std::path::Path;

use super::{CHUNK, NotRead, read_inside};

const MOST: u64 = 1024 * 1024;

fn read(root: &Path, path: &Path) -> Result<Vec<u8>, NotRead> {
    read_inside(root, path, MOST, &|| true)
}

#[test]
fn reads_a_plain_file_up_to_the_limit() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a.txt");
    fs::write(&file, "text").unwrap();
    assert_eq!(read(dir.path(), &file).unwrap(), b"text");
    let short = read_inside(dir.path(), &file, 3, &|| true);
    assert!(matches!(short, Err(NotRead::TooLarge)));
    assert!(matches!(
        read(dir.path(), dir.path()),
        Err(NotRead::NotPlain)
    ));
    let gone = read(dir.path(), &dir.path().join("gone"));
    assert!(matches!(gone, Err(NotRead::Io(_))));
}

#[test]
fn stops_between_two_pieces() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a.txt");
    fs::write(&file, vec![b'a'; CHUNK * 3]).unwrap();
    let asked = Cell::new(0);
    let go_on = || {
        asked.set(asked.get() + 1);
        asked.get() < 3
    };
    let read = read_inside(dir.path(), &file, MOST, &go_on);
    assert!(matches!(read, Err(NotRead::Stopped)));
    assert_eq!(asked.get(), 3);
}

#[cfg(unix)]
#[test]
fn a_link_is_followed_only_inside_the_folder() {
    use std::os::unix::fs::symlink;
    let dir = tempfile::tempdir().unwrap();
    let (root, out) = (dir.path().join("project"), dir.path().join("secret"));
    fs::create_dir(&root).unwrap();
    fs::write(&out, "secret").unwrap();
    fs::write(root.join("a"), "text").unwrap();
    symlink(root.join("a"), root.join("inside")).unwrap();
    symlink(&out, root.join("file")).unwrap();
    symlink(dir.path(), root.join("folder")).unwrap();
    symlink("/dev/zero", root.join("device")).unwrap();
    symlink(root.join("loop"), root.join("loop")).unwrap();

    assert_eq!(read(&root, &root.join("inside")).unwrap(), b"text");
    let outside = ["file", "folder/secret", "device", "../secret"];
    for name in outside {
        let read = read(&root, &root.join(name));
        assert!(matches!(read, Err(NotRead::Outside)), "{name}: {read:?}");
    }
    read(&root, &root.join("loop")).unwrap_err();
    // The project itself can be opened through a link.
    symlink(&root, dir.path().join("link")).unwrap();
    let link = dir.path().join("link");
    assert_eq!(read(&link, &link.join("a")).unwrap(), b"text");
}

#[cfg(target_os = "linux")]
#[test]
fn a_pipe_is_not_opened() {
    use rustix::fs::{CWD, FileType, Mode, mknodat};
    let dir = tempfile::tempdir().unwrap();
    let pipe = dir.path().join("pipe");
    mknodat(CWD, &pipe, FileType::Fifo, Mode::RUSR | Mode::WUSR, 0).unwrap();
    assert!(matches!(read(dir.path(), &pipe), Err(NotRead::NotPlain)));
}
