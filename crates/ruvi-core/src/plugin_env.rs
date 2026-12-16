//! The environment a plugin process starts with.
//!
//! A plugin never inherits Ruvi's whole environment: API keys, tokens and
//! the addresses of the D-Bus session bus or the ssh agent would reach every
//! plugin. It gets only the variables in [`BASE_VARS`] (plus [`BASE_PREFIXES`])
//! and the names the user lists in `[plugins.<name>] env = [...]`
//! (`:help plugin-env`). This module is pure: it filters a list of
//! variables, so it can be tested without touching the process environment.

use std::ffi::{OsStr, OsString};

/// Variables every plugin gets when Ruvi has them: what programs need to find
/// other programs, the home and data directories, the language and the
/// terminal. `XDG_RUNTIME_DIR` is left out on purpose: it is where the
/// D-Bus and ssh-agent sockets live.
#[cfg(not(windows))]
pub const BASE_VARS: &[&str] = &[
    "PATH",
    "HOME",
    "USER",
    "LOGNAME",
    "LANG",
    "LANGUAGE",
    "TERM",
    "COLORTERM",
    "TZ",
    "TMPDIR",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_CACHE_HOME",
    "XDG_STATE_HOME",
];

/// Variables every plugin gets when Ruvi has them: what Windows programs need
/// to start, find other programs and find the user's directories.
#[cfg(windows)]
pub const BASE_VARS: &[&str] = &[
    "PATH",
    "PATHEXT",
    "SYSTEMROOT",
    "SYSTEMDRIVE",
    "WINDIR",
    "COMSPEC",
    "TEMP",
    "TMP",
    "USERNAME",
    "USERPROFILE",
    "APPDATA",
    "LOCALAPPDATA",
    "LANG",
    "TERM",
    "COLORTERM",
    "TZ",
];

/// Prefixes of variables every plugin gets: the locale categories
/// (`LC_ALL`, `LC_CTYPE`, ...).
pub const BASE_PREFIXES: &[&str] = &["LC_"];

/// Whether `name` can be listed in `[plugins.<name>] env`: an ASCII letter or `_`,
/// then ASCII letters, digits or `_`.
#[must_use]
pub fn valid_env_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Compares variable names the way the OS does: case-insensitively on
/// Windows, exactly elsewhere.
fn same_name(a: &str, b: &str) -> bool {
    if cfg!(windows) {
        a.eq_ignore_ascii_case(b)
    } else {
        a == b
    }
}

fn has_prefix(name: &str, prefix: &str) -> bool {
    name.get(..prefix.len())
        .is_some_and(|head| same_name(head, prefix))
}

/// Whether a plugin may see the variable `name`, given the extra names the
/// user passes to it.
#[must_use]
pub fn passes(name: &OsStr, extra: &[String]) -> bool {
    let Some(name) = name.to_str() else {
        return false;
    };
    BASE_VARS.iter().any(|base| same_name(name, base))
        || BASE_PREFIXES.iter().any(|prefix| has_prefix(name, prefix))
        || extra.iter().any(|wanted| same_name(name, wanted))
}

/// The variables of `parent` (usually [`std::env::vars_os`]) that a plugin
/// gets, in their original order.
pub fn plugin_env(
    parent: impl IntoIterator<Item = (OsString, OsString)>,
    extra: &[String],
) -> Vec<(OsString, OsString)> {
    parent
        .into_iter()
        .filter(|(name, _)| passes(name, extra))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars(pairs: &[(&str, &str)]) -> Vec<(OsString, OsString)> {
        pairs
            .iter()
            .map(|(k, v)| (OsString::from(k), OsString::from(v)))
            .collect()
    }

    fn names(env: &[(OsString, OsString)]) -> Vec<&str> {
        env.iter().map(|(k, _)| k.to_str().unwrap()).collect()
    }

    /// Secrets and socket addresses in Ruvi's environment never reach a
    /// plugin unless the user names them; the basics do.
    #[test]
    fn secrets_are_dropped_and_basics_kept() {
        let parent = vars(&[
            ("PATH", "/usr/bin"),
            ("ANTHROPIC_API_KEY", "sk-secret"),
            ("GITHUB_TOKEN", "ghp-secret"),
            ("AWS_SECRET_ACCESS_KEY", "aws-secret"),
            ("SSH_AUTH_SOCK", "/run/user/1000/ssh"),
            ("DBUS_SESSION_BUS_ADDRESS", "unix:path=/run/user/1000/bus"),
            ("XDG_RUNTIME_DIR", "/run/user/1000"),
            ("LC_ALL", "C.UTF-8"),
            ("TERM", "xterm"),
        ]);
        let env = plugin_env(parent, &[]);
        assert_eq!(names(&env), ["PATH", "LC_ALL", "TERM"]);
        assert!(
            env.iter()
                .all(|(_, v)| !v.to_str().unwrap().contains("secret"))
        );
    }

    /// A name the user lists in `env` passes with its value; others still
    /// do not.
    #[test]
    fn extra_names_pass() {
        let parent = vars(&[
            ("ANTHROPIC_API_KEY", "sk-secret"),
            ("GITHUB_TOKEN", "ghp-secret"),
        ]);
        let env = plugin_env(parent, &["ANTHROPIC_API_KEY".to_owned()]);
        assert_eq!(env, vars(&[("ANTHROPIC_API_KEY", "sk-secret")]));
    }

    /// A prefix only matches at the start, and an extra name must match
    /// whole: `PATH` does not let `PATHOLOGICAL_TOKEN` through.
    #[test]
    fn matches_whole_names_only() {
        let parent = vars(&[
            ("PATHOLOGICAL_TOKEN", "x"),
            ("MY_LC_SECRET", "x"),
            ("API_KEY_2", "x"),
        ]);
        assert_eq!(plugin_env(parent, &["API_KEY".to_owned()]), [] as [_; 0]);
    }

    /// Names in `env` must look like variable names, so `=` or an empty name
    /// cannot sneak into the process environment.
    #[test]
    fn validates_names() {
        assert!(valid_env_name("ANTHROPIC_API_KEY"));
        assert!(valid_env_name("_x1"));
        for bad in ["", "1ABC", "A=B", "A B", "A-B", "Ä"] {
            assert!(!valid_env_name(bad), "{bad:?}");
        }
    }
}
