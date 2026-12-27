//! What the trampoline does besides for a service's sandbox.

use std::collections::BTreeMap;
use std::ffi::OsString;

use ruvi_plugin_sdk::services::Limits;

use super::super::ArgsError;

/// Trampoline option: this is a sandbox that a service asked for. The next
/// ones only mean something after it.
pub(in crate::sandbox) const CHILD_FLAG: &str = "--child";
/// Trampoline option: TCP stays open, in a network that has nothing else.
const LOOPBACK_FLAG: &str = "--loopback";
/// Trampoline option: a variable of the program, `NAME=value`.
const ENV_FLAG: &str = "--env";
/// Trampoline options for [`Limits`].
const CPU_FLAG: &str = "--limit-cpu";
const FILE_FLAG: &str = "--limit-file";
const OPEN_FILES_FLAG: &str = "--limit-open-files";
const ADDRESS_SPACE_FLAG: &str = "--limit-address-space";

/// Rules that only a sandbox made for a service has. The trampoline then also
/// says nothing when all is well: the program's stderr belongs to the service.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChildRules {
    /// Resource limits.
    pub limits: Limits,
    /// Whether TCP is open. Only safe inside bubblewrap, whose network
    /// namespace leads nowhere.
    pub loopback: bool,
    /// Variables for the program. They go through the arguments because the
    /// trampoline itself must not see them: `LD_PRELOAD` would run in it.
    pub env: BTreeMap<String, String>,
}

impl ChildRules {
    pub(in crate::sandbox) fn to_args(&self) -> Vec<OsString> {
        let mut args = vec![OsString::from(CHILD_FLAG)];
        if self.loopback {
            args.push(LOOPBACK_FLAG.into());
        }
        let limits = &self.limits;
        for (flag, limit) in [
            (CPU_FLAG, limits.cpu_seconds),
            (FILE_FLAG, limits.file_bytes),
            (OPEN_FILES_FLAG, limits.open_files),
            (ADDRESS_SPACE_FLAG, limits.address_space_bytes),
        ] {
            if let Some(limit) = limit {
                args.extend([flag.into(), limit.to_string().into()]);
            }
        }
        for (name, value) in &self.env {
            args.extend([ENV_FLAG.into(), format!("{name}={value}").into()]);
        }
        args
    }

    /// Reads the option `flag`, whose value comes from `next`. `false` when it
    /// isn't one of these.
    pub(in crate::sandbox) fn read_arg(
        &mut self,
        flag: &str,
        next: impl FnOnce() -> Option<OsString>,
    ) -> Result<bool, ArgsError> {
        if flag == LOOPBACK_FLAG {
            self.loopback = true;
            return Ok(true);
        }
        if ![
            CPU_FLAG,
            FILE_FLAG,
            OPEN_FILES_FLAG,
            ADDRESS_SPACE_FLAG,
            ENV_FLAG,
        ]
        .contains(&flag)
        {
            return Ok(false);
        }
        let bad = || ArgsError::BadValue(flag.to_owned());
        let value = next().and_then(|value| value.into_string().ok());
        let value = value.ok_or_else(bad)?;
        if flag == ENV_FLAG {
            let (name, value) = value.split_once('=').ok_or_else(bad)?;
            self.env.insert(name.to_owned(), value.to_owned());
            return Ok(true);
        }
        let limit = Some(value.parse().map_err(|_| bad())?);
        match flag {
            CPU_FLAG => self.limits.cpu_seconds = limit,
            FILE_FLAG => self.limits.file_bytes = limit,
            OPEN_FILES_FLAG => self.limits.open_files = limit,
            _ => self.limits.address_space_bytes = limit,
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sandbox::SandboxPolicy;

    #[test]
    fn the_rules_survive_the_command_line() {
        let env = [("A", "b=c"), ("LD_PRELOAD", "/x.so"), ("EMPTY", "")];
        let rules = ChildRules {
            limits: Limits {
                cpu_seconds: Some(1),
                file_bytes: Some(2),
                open_files: Some(3),
                address_space_bytes: Some(4),
            },
            loopback: true,
            env: env.map(|(k, v)| (k.to_owned(), v.to_owned())).into(),
        };
        for child in [Some(rules), Some(ChildRules::default()), None] {
            let policy = SandboxPolicy {
                child,
                ..SandboxPolicy::default()
            };
            let mut args = policy.to_args();
            args.push("program".into());
            let read = SandboxPolicy::parse_args(args).unwrap();
            assert_eq!(read.policy, policy);
        }
    }

    #[test]
    fn a_wrong_rule_stops_the_start() {
        for args in [
            vec!["--loopback", "--", "p"],
            vec!["--child", "--limit-cpu", "x", "--", "p"],
            vec!["--child", "--limit-cpu"],
            vec!["--child", "--env", "NAME", "--", "p"],
        ] {
            let args = args.into_iter().map(OsString::from);
            assert!(SandboxPolicy::parse_args(args).is_err());
        }
    }
}
