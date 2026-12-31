//! The trash of Linux desktops, as the Freedesktop.org Trash specification
//! 1.0 describes it: <https://specifications.freedesktop.org/trash/1.0>.
//!
//! A trash folder has `files`, with what was deleted, and `info`, with a
//! small text for each that says where it was and since when it is gone. The
//! user's own one is in their home. A file on another disk goes to a trash
//! folder on that disk.

use std::ffi::{OsStr, OsString};
use std::fmt::Write as _;
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, ErrorKind, Write as _};
use std::os::unix::ffi::{OsStrExt as _, OsStringExt as _};
use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use super::TrashError;
use crate::no_links::Folder;
use crate::timed::run_until;

const INFO_ENDING: &str = ".trashinfo";
/// The longest name Linux file systems hold, in bytes.
const MOST_NAME_BYTES: usize = 255;
/// Files of one name in a trash folder before Ruvi gives up.
const MOST_SAME_NAME: u32 = 10_000;
/// Only the user reads what is in their trash.
const PRIVATE_FOLDER: u32 = 0o700;
const PRIVATE_FILE: u32 = 0o600;
/// In a shared folder with this bit, users can't touch the files of others.
const STICKY: u32 = 0o1000;
/// As `YYYY-MM-DDThh:mm:ss`, in the user's time zone.
const DATE_FORMAT: &str = "+%Y-%m-%dT%H:%M:%S";
const DATE_SHAPE: &[u8] = b"0000-00-00T00:00:00";
/// The most `date` may write. A longer text is no date.
const MOST_DATE_BYTES: u64 = 64;
/// How long `date` may take. The user waits for it.
const DATE_LIMIT: Duration = Duration::from_secs(3);

pub(super) fn move_to_trash(path: &Path) -> Result<(), TrashError> {
    let home = home_trash(std::env::var_os("XDG_DATA_HOME"), std::env::var_os("HOME"));
    trash_with(path, &home.ok_or(TrashError::NoHome)?)
}

/// The user's own trash folder. The specification ignores a relative path.
fn home_trash(data_home: Option<OsString>, home: Option<OsString>) -> Option<PathBuf> {
    let absolute = |var: Option<OsString>| var.map(PathBuf::from).filter(|p| p.is_absolute());
    let data = absolute(data_home).or_else(|| Some(absolute(home)?.join(".local/share")))?;
    Some(data.join("Trash"))
}

fn trash_with(path: &Path, home: &Path) -> Result<(), TrashError> {
    let source = Source::find(path)?;
    let date = local_date().map_err(TrashError::Clock)?;
    let trash = Trash::in_home(home).map_err(TrashError::Folder)?;
    let other_disk = match trash.take(&source, &source.path, &date) {
        Err(err) if err.kind() == ErrorKind::CrossesDevices => err,
        done => return done.map_err(TrashError::Move),
    };
    // The same disk seen through two places: it has no other trash.
    if trash.disk().map_err(TrashError::Folder)? == source.disk {
        return Err(TrashError::OtherDisk(other_disk));
    }
    let top = source.top_of_disk().map_err(TrashError::OtherDisk)?;
    let within = source.path.strip_prefix(top).unwrap_or(&source.path);
    let trash = Trash::on_disk(top).map_err(TrashError::OtherDisk)?;
    let moved = trash.take(&source, within, &date);
    moved.map_err(TrashError::OtherDisk)
}

/// What goes to the trash, held by its open folder: a folder of its path that
/// becomes a link meanwhile can't lead to another file.
struct Source {
    folder: Folder,
    name: OsString,
    /// Without links, except when it is one itself.
    path: PathBuf,
    is_folder: bool,
    /// The disk its folder is on.
    disk: u64,
}

impl Source {
    fn find(path: &Path) -> Result<Self, TrashError> {
        let name = path.file_name().ok_or(TrashError::NoName)?.to_owned();
        let parent = match path.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent,
            _ => Path::new("."),
        };
        // Not the whole path: that would follow a link to its target.
        let parent = parent.canonicalize().map_err(TrashError::Missing)?;
        let folder = open_folder(&parent).map_err(TrashError::Missing)?;
        let file = fs::symlink_metadata(folder.join(&name)).map_err(TrashError::Missing)?;
        let disk = disk_of(&folder).map_err(TrashError::Missing)?;
        Ok(Self {
            path: parent.join(&name),
            is_folder: file.is_dir(),
            folder,
            name,
            disk,
        })
    }

    fn open_path(&self) -> PathBuf {
        self.folder.join(&self.name)
    }

    /// The highest folder that is still on the same disk.
    fn top_of_disk(&self) -> io::Result<&Path> {
        let mut top = None;
        for folder in self.path.ancestors().skip(1) {
            if fs::metadata(folder)?.dev() != self.disk {
                break;
            }
            top = Some(folder);
        }
        top.ok_or_else(|| ErrorKind::NotFound.into())
    }
}

/// An open trash folder.
struct Trash {
    files: Folder,
    info: Folder,
}

impl Trash {
    /// The one in the user's home. Links are fine there: the user made them.
    fn in_home(home: &Path) -> io::Result<Self> {
        let open = |name| {
            let folder = home.join(name);
            make_folders(&folder)?;
            open_folder(&folder.canonicalize()?)
        };
        Ok(Self {
            files: open("files")?,
            info: open("info")?,
        })
    }

    /// The user's one at the top of another disk: in the shared `.Trash`, if
    /// an administrator made it, or their own.
    fn on_disk(top: &Path) -> io::Result<Self> {
        let user = rustix::process::geteuid().as_raw();
        let shared = top.join(".Trash");
        let safe =
            fs::symlink_metadata(&shared).is_ok_and(|m| m.is_dir() && m.mode() & STICKY != 0);
        if safe && let Ok(trash) = Self::of_user(&shared.join(user.to_string()), user) {
            return Ok(trash);
        }
        Self::of_user(&top.join(format!(".Trash-{user}")), user)
    }

    /// Others may write at the top of the disk, so each folder has to be the
    /// user's, and no link.
    fn of_user(folder: &Path, user: u32) -> io::Result<Self> {
        let open = |path: &Path| {
            match DirBuilder::new().mode(PRIVATE_FOLDER).create(path) {
                Err(err) if err.kind() != ErrorKind::AlreadyExists => return Err(err),
                _ => {}
            }
            let folder = open_folder(path)?;
            if fs::metadata(folder.join(OsStr::new(".")))?.uid() != user {
                let why = format!("{} belongs to another user", path.display());
                return Err(io::Error::new(ErrorKind::PermissionDenied, why));
            }
            Ok(folder)
        };
        open(folder)?;
        Ok(Self {
            files: open(&folder.join("files"))?,
            info: open(&folder.join("info"))?,
        })
    }

    fn disk(&self) -> io::Result<u64> {
        disk_of(&self.files)
    }

    /// Moves `source` in, under a name that is still free. `origin` is where
    /// the user can put it back.
    fn take(&self, source: &Source, origin: &Path, date: &str) -> io::Result<()> {
        let text = info_text(origin, date);
        for copy in 1..=MOST_SAME_NAME {
            let name = name_in_trash(&source.name, copy);
            let mut info_name = name.clone();
            info_name.push(INFO_ENDING);
            let (info, place) = (self.info.join(&info_name), self.files.join(&name));

            // Making the info file is what claims the name, for every program
            // that follows the specification.
            match write_info(&info, &text) {
                Err(err) if err.kind() == ErrorKind::AlreadyExists => continue,
                done => done?,
            }
            match move_into(source, &place) {
                Err(err) => {
                    // Not when it seems to be gone: it could be in the trash,
                    // where only the info file tells its origin.
                    if source.open_path().symlink_metadata().is_ok() {
                        let _ = fs::remove_file(&info);
                    }
                    if err.kind() != ErrorKind::AlreadyExists {
                        return Err(err);
                    }
                }
                Ok(()) => return Ok(()),
            }
        }
        let why = "the trash has too many files with this name";
        Err(io::Error::new(ErrorKind::AlreadyExists, why))
    }
}

/// Renames `source` to `place`, only if nothing is there. A plain rename
/// would replace what is, so an empty file or folder holds the place first.
fn move_into(source: &Source, place: &Path) -> io::Result<()> {
    if source.is_folder {
        DirBuilder::new().mode(PRIVATE_FOLDER).create(place)?;
    } else {
        new_file(place)?;
    }
    let from = source.open_path();
    // A file that vanished has its own error: here, one means "try a new name".
    let failed = match fs::rename(&from, place) {
        Err(err) if err.kind() == ErrorKind::AlreadyExists => io::Error::other(err),
        Err(err) => err,
        Ok(()) => return Ok(()),
    };
    // A network disk can report a failure after it did move the file. So the
    // empty one goes only while the real one is known to be where it was.
    if from.symlink_metadata().is_ok() {
        let _ = if source.is_folder {
            fs::remove_dir(place)
        } else {
            fs::remove_file(place)
        };
    }
    Err(failed)
}

/// Writes the info file to the disk before anything moves. Leaves none behind
/// if it can't.
fn write_info(info: &Path, text: &str) -> io::Result<()> {
    let mut file = new_file(info)?;
    let written = file
        .write_all(text.as_bytes())
        .and_then(|()| file.sync_all());
    if written.is_err() {
        let _ = fs::remove_file(info);
    }
    written
}

fn new_file(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(PRIVATE_FILE)
        .open(path)
}

fn make_folders(path: &Path) -> io::Result<()> {
    DirBuilder::new()
        .recursive(true)
        .mode(PRIVATE_FOLDER)
        .create(path)
}

fn open_folder(path: &Path) -> io::Result<Folder> {
    Folder::open(path)?.ok_or_else(|| {
        let why = format!(
            "{} is not a folder, or a link is in the way",
            path.display()
        );
        io::Error::new(ErrorKind::NotADirectory, why)
    })
}

fn disk_of(folder: &Folder) -> io::Result<u64> {
    Ok(fs::metadata(folder.join(OsStr::new(".")))?.dev())
}

/// `name`, or `name.2` and so on for the next ones, cut where the name of the
/// info file would be too long. The info file has the whole name.
fn name_in_trash(name: &OsStr, copy: u32) -> OsString {
    let number = if copy > 1 {
        format!(".{copy}")
    } else {
        String::new()
    };
    let room = MOST_NAME_BYTES - INFO_ENDING.len() - number.len();
    let bytes = name.as_bytes();
    let mut cut = bytes[..bytes.len().min(room)].to_vec();
    if let (true, Err(err)) = (cut.len() < bytes.len(), std::str::from_utf8(&cut))
        && err.error_len().is_none()
    {
        // Not in the middle of a letter.
        cut.truncate(err.valid_up_to());
    }
    cut.extend_from_slice(number.as_bytes());
    OsString::from_vec(cut)
}

fn info_text(origin: &Path, date: &str) -> String {
    let mut text = String::from("[Trash Info]\nPath=");
    for &byte in origin.as_os_str().as_bytes() {
        if byte.is_ascii_alphanumeric() || b"/-._~".contains(&byte) {
            text.push(char::from(byte));
        } else {
            // Writing to a string never fails.
            let _ = write!(text, "%{byte:02X}");
        }
    }
    text.push_str("\nDeletionDate=");
    text.push_str(date);
    text.push('\n');
    text
}

/// Now, in the user's time zone. Rust's standard library knows no time zones,
/// and every Linux system has `date`.
fn local_date() -> io::Result<String> {
    let mut date = crate::sandbox::system_command("date");
    date.arg(DATE_FORMAT);
    date_from(date, Instant::now() + DATE_LIMIT)
}

/// The date that `program` writes before `deadline`.
fn date_from(program: Command, deadline: Instant) -> io::Result<String> {
    let (status, said) = run_until(program, MOST_DATE_BYTES, deadline)
        .map_err(|err| io::Error::new(err.kind(), format!("`date`: {err}")))?;
    let text = String::from_utf8_lossy(&said).trim_end().to_owned();
    let fits = text.len() == DATE_SHAPE.len()
        && text.bytes().zip(DATE_SHAPE).all(|(byte, &shape)| {
            if shape == b'0' {
                byte.is_ascii_digit()
            } else {
                byte == shape
            }
        });
    if status.success() && fits {
        Ok(text)
    } else {
        Err(io::Error::other("`date` gave no date"))
    }
}

#[cfg(test)]
#[path = "freedesktop_tests.rs"]
mod tests;
