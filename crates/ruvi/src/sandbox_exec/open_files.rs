//! Files that the terminal, or whatever started it, left open in Ruvi.
//!
//! Every program inherits them from the one that starts it, bubblewrap's
//! included, and a sandbox doesn't take away what is already open. So
//! `ruvi --services` closes them before it does anything else, and nothing
//! starts with one that is still open.

use std::io::ErrorKind;
use std::os::fd::RawFd;
use std::path::Path;

/// What the system says about this process.
const PROCESS: &str = "/proc/self";
/// A link for each open file.
const FILES: &str = "fd";
/// How each file is open.
const FILES_INFO: &str = "fdinfo";
/// The field with a file's flags, in octal.
const FLAGS_FIELD: &str = "flags:";
/// Flag of a file that the next program doesn't get.
const CLOSES_ON_EXEC: u32 = 0o2_000_000;
/// Standard input, output and error come first.
const LAST_STANDARD: RawFd = 2;

/// Checks that a program started from here gets its standard files only.
///
/// # Errors
/// Which file is open, and what the user can do.
pub(crate) fn refuse_open_files() -> Result<(), String> {
    match first_open_file()? {
        None => Ok(()),
        Some((number, name)) => Err(format!(
            "the terminal left {name} open in Ruvi (file {number}), and a service would get it. \
             Start Ruvi in tmux or in another terminal"
        )),
    }
}

/// Closes the files that a program started from here would get besides its
/// standard ones, whatever they are. Only for the first moment of a process
/// that expects no such file: later the numbers are of files in use.
///
/// # Errors
/// Which file is still open.
pub(crate) fn close_open_files() -> Result<(), String> {
    for number in open_files()? {
        if is_inherited(Path::new(PROCESS), number)? {
            // Whether it worked is asked of the system right after.
            let _ = nix::unistd::close(number);
        }
    }
    refuse_open_files()
}

/// The first file that a started program would inherit.
fn first_open_file() -> Result<Option<(RawFd, String)>, String> {
    for number in open_files()? {
        if is_inherited(Path::new(PROCESS), number)? {
            let link = Path::new(PROCESS).join(FILES).join(number.to_string());
            let name = std::fs::read_link(link).unwrap_or_default();
            let name = crate::external_plugins::confirm::sanitize_line(&name.to_string_lossy());
            return Ok(Some((number, name)));
        }
    }
    Ok(None)
}

/// The numbers of the files that are open besides the standard ones, and of
/// the one that listed them, which is closed by now.
fn open_files() -> Result<Vec<RawFd>, String> {
    let mut numbers = Vec::new();
    for entry in std::fs::read_dir(Path::new(PROCESS).join(FILES)).map_err(|err| fail(&err))? {
        let name = entry.map_err(|err| fail(&err))?.file_name();
        let number = name.to_str().and_then(|name| name.parse::<RawFd>().ok());
        numbers.push(number.ok_or("cannot tell which files are open")?);
    }
    numbers.retain(|number| *number > LAST_STANDARD);
    numbers.sort_unstable();
    Ok(numbers)
}

/// Whether the next program gets the file `number` of `process`.
fn is_inherited(process: &Path, number: RawFd) -> Result<bool, String> {
    let number = number.to_string();
    match std::fs::read_to_string(process.join(FILES_INFO).join(&number)) {
        Ok(info) => closes_on_exec(&info)
            .map(|closes| !closes)
            .ok_or_else(|| "cannot tell which files are open".to_owned()),
        // Only a file that is gone too was closed by now.
        Err(err) => match process.join(FILES).join(&number).symlink_metadata() {
            Err(gone) if gone.kind() == ErrorKind::NotFound => Ok(false),
            _ => Err(fail(&err)),
        },
    }
}

fn fail(err: &std::io::Error) -> String {
    format!("cannot tell which files are open: {err}")
}

/// Whether the file with this `info` stays out of the next program.
fn closes_on_exec(info: &str) -> Option<bool> {
    let flags = info
        .lines()
        .find_map(|line| line.strip_prefix(FLAGS_FIELD))?;
    let flags = u32::from_str_radix(flags.trim(), 8).ok()?;
    Some(flags & CLOSES_ON_EXEC != 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_flags_say_which_files_the_next_program_gets() {
        assert_eq!(
            closes_on_exec("pos:\t0\nflags:\t0100002\nmnt_id:\t1\n"),
            Some(false)
        );
        assert_eq!(closes_on_exec("pos:\t0\nflags:\t02100000\n"), Some(true));
        // Not knowing must not look like a yes.
        assert_eq!(closes_on_exec("pos:\t0\n"), None);
        assert_eq!(closes_on_exec("flags:\tx\n"), None);
    }

    /// Why: a system that hides how files are open must not make them look
    /// closed, or a service would get them.
    #[test]
    fn a_file_that_the_system_hides_is_not_taken_for_closed() {
        let process = tempfile::tempdir().unwrap();
        std::fs::create_dir(process.path().join(FILES)).unwrap();
        assert_eq!(is_inherited(process.path(), 7), Ok(false));

        std::os::unix::fs::symlink("/gone", process.path().join(FILES).join("7")).unwrap();
        assert!(is_inherited(process.path(), 7).is_err());
    }
}
