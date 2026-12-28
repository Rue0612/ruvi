//! A policy as arguments of the trampoline, and back.

use std::ffi::OsString;
use std::path::PathBuf;

use thiserror::Error;

use super::child::{CHILD_FLAG, ChildRules};
use super::places::Place;
use super::{
    EXECUTE_FLAG, LISTEN_LOCAL_FLAG, PLACE_FLAG, PLUGIN_FLAG, PROGRAM_SEPARATOR, READ_FLAG,
    REQUIRE_LANDLOCK_FLAG, SERVICE_FLAG, SITE_FILTER_FLAG, SandboxPolicy, WRITE_FLAG,
};

/// What the trampoline was asked to run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SandboxedCommand {
    /// The rules to apply.
    pub policy: SandboxPolicy,
    /// Program to run once the rules apply.
    pub program: OsString,
    /// Its arguments.
    pub args: Vec<OsString>,
}

/// Why the trampoline arguments could not be read.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum ArgsError {
    /// An option that takes a path was last.
    #[error("`{0}` needs a path")]
    MissingPath(String),
    /// A `--place` without a valid file after its path.
    #[error("`{PLACE_FLAG}` needs a path and which file it is")]
    BadPlace,
    /// An option whose value makes no sense.
    #[error("`{0}` needs a valid value")]
    BadValue(String),
    /// An option the trampoline does not know.
    #[error("unknown option `{0}`")]
    Unknown(String),
    /// Nothing after `--`.
    #[error("no program to run after `--`")]
    NoProgram,
}

impl SandboxPolicy {
    /// The trampoline options for this policy, ending with `--` (the caller
    /// appends the program and its arguments).
    #[must_use]
    pub fn to_args(&self) -> Vec<OsString> {
        let mut args = Vec::new();
        for (flag, paths) in [
            (READ_FLAG, &self.read),
            (WRITE_FLAG, &self.write),
            (EXECUTE_FLAG, &self.execute),
            (LISTEN_LOCAL_FLAG, &self.listen_local),
        ] {
            for path in paths {
                args.push(OsString::from(flag));
                args.push(path.as_os_str().to_owned());
            }
        }
        for (path, place) in &self.places {
            args.push(OsString::from(PLACE_FLAG));
            args.push(path.as_os_str().to_owned());
            args.push(OsString::from(place.to_arg()));
        }
        if let Some(socket) = &self.site_filter {
            args.push(OsString::from(SITE_FILTER_FLAG));
            args.push(socket.as_os_str().to_owned());
        }
        if self.require_landlock {
            args.push(OsString::from(REQUIRE_LANDLOCK_FLAG));
        }
        if self.service {
            args.push(OsString::from(SERVICE_FLAG));
        }
        if let Some(plugin) = &self.plugin {
            args.push(OsString::from(PLUGIN_FLAG));
            args.push(OsString::from(plugin));
        }
        args.extend(self.child.iter().flat_map(ChildRules::to_args));
        args.push(OsString::from(PROGRAM_SEPARATOR));
        args
    }

    /// Reads the trampoline arguments (everything after
    /// [`super::SANDBOX_EXEC_FLAG`]).
    ///
    /// # Errors
    ///
    /// See [`ArgsError`].
    pub fn parse_args(
        args: impl IntoIterator<Item = OsString>,
    ) -> Result<SandboxedCommand, ArgsError> {
        let mut policy = Self::default();
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            let list = match arg.to_str() {
                Some(PROGRAM_SEPARATOR) => {
                    let program = args.next().ok_or(ArgsError::NoProgram)?;
                    return Ok(SandboxedCommand {
                        policy,
                        program,
                        args: args.collect(),
                    });
                }
                Some(SITE_FILTER_FLAG) => {
                    let socket = args.next().ok_or_else(|| {
                        ArgsError::MissingPath(arg.to_string_lossy().into_owned())
                    })?;
                    policy.site_filter = Some(PathBuf::from(socket));
                    continue;
                }
                Some(PLACE_FLAG) => {
                    let path = args.next().ok_or(ArgsError::BadPlace)?;
                    let place = args.next().ok_or(ArgsError::BadPlace)?;
                    let place = place.to_str().and_then(Place::parse);
                    let place = place.ok_or(ArgsError::BadPlace)?;
                    policy.places.insert(PathBuf::from(path), place);
                    continue;
                }
                Some(REQUIRE_LANDLOCK_FLAG) => {
                    policy.require_landlock = true;
                    continue;
                }
                Some(SERVICE_FLAG) => {
                    policy.service = true;
                    continue;
                }
                Some(PLUGIN_FLAG) => {
                    let name = args.next().ok_or_else(|| {
                        ArgsError::MissingPath(arg.to_string_lossy().into_owned())
                    })?;
                    policy.plugin = Some(name.to_string_lossy().into_owned());
                    continue;
                }
                Some(READ_FLAG) => &mut policy.read,
                Some(WRITE_FLAG) => &mut policy.write,
                Some(EXECUTE_FLAG) => &mut policy.execute,
                Some(LISTEN_LOCAL_FLAG) => &mut policy.listen_local,
                Some(CHILD_FLAG) => {
                    policy.child = Some(ChildRules::default());
                    continue;
                }
                other => {
                    if let (Some(child), Some(flag)) = (&mut policy.child, other)
                        && child.read_arg(flag, || args.next())?
                    {
                        continue;
                    }
                    return Err(ArgsError::Unknown(arg.to_string_lossy().into_owned()));
                }
            };
            let path = args
                .next()
                .ok_or_else(|| ArgsError::MissingPath(arg.to_string_lossy().into_owned()))?;
            list.push(PathBuf::from(path));
        }
        Err(ArgsError::NoProgram)
    }
}
