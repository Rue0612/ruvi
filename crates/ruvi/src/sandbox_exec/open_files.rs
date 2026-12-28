//! Files that the terminal, or whatever started it, left open in Ruvi.
//!
//! Every program inherits them from the one that starts it, bubblewrap's
//! included, and a sandbox doesn't take away what is already open. Ruvi can't
//! close files it doesn't know without `unsafe`, so nothing starts with them.

use std::os::fd::RawFd;
use std::path::Path;

const OPEN_FILES: &str = "/proc/self/fd";
const OPEN_FILES_INFO: &str = "/proc/self/fdinfo";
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

/// The first file that a started program would inherit.
fn first_open_file() -> Result<Option<(RawFd, String)>, String> {
    let fail = |err: std::io::Error| format!("cannot tell which files are open: {err}");
    let mut numbers = Vec::new();
    for entry in std::fs::read_dir(OPEN_FILES).map_err(fail)? {
        let name = entry.map_err(fail)?.file_name();
        let number = name.to_str().and_then(|name| name.parse::<RawFd>().ok());
        numbers.push(number.ok_or("cannot tell which files are open")?);
    }
    numbers.sort_unstable();
    for number in numbers.into_iter().filter(|number| *number > LAST_STANDARD) {
        // The one that listed the folder is closed by now.
        let Ok(name) = std::fs::read_link(Path::new(OPEN_FILES).join(number.to_string())) else {
            continue;
        };
        let info = Path::new(OPEN_FILES_INFO).join(number.to_string());
        let info = std::fs::read_to_string(info).map_err(fail)?;
        if !closes_on_exec(&info).ok_or("cannot tell which files are open")? {
            let name = crate::external_plugins::confirm::sanitize_line(&name.to_string_lossy());
            return Ok(Some((number, name)));
        }
    }
    Ok(None)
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
}
