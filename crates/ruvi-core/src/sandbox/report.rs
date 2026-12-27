//! Trampoline stderr reporting and unsandboxed-platform checks.
//!
//! When running with Landlock alone (without bubblewrap), Landlock cannot
//! carve out read-only subpaths under a writable parent directory: `.git`
//! under a writable project (`project-write`), and the admin directories of
//! the user's other linked worktrees under the writable `.git/worktrees`
//! (`git-write`), remain writable until bubblewrap is installed.
//! [`SandboxReport::warning`] reports this caveat.

use std::ffi::OsStr;

use super::{BUBBLEWRAP_PROGRAM, GIT_DIR, SandboxLauncher, SandboxPolicy};

/// Prefix of the one line the trampoline writes on stderr before it runs
/// the program: either a [`SandboxReport`] or an error.
pub const REPORT_PREFIX: &str = "ruvi-sandbox: ";
/// Key of the Landlock ABI in the report line (`landlock-abi=<n>`).
const LANDLOCK_ABI_KEY: &str = "landlock-abi=";
/// Marks an error line (`ruvi-sandbox: error: <reason>`).
pub const ERROR_MARK: &str = "error: ";

/// First Landlock ABI that can restrict TCP (Linux 6.7).
pub const NETWORK_MIN_LANDLOCK_ABI: u32 = 4;

/// Name of the `[plugin.<name>]` key that lets a plugin run on a system without
/// a sandbox (decision 0006, `:help plugin-sandbox`).
pub const ALLOW_UNSANDBOXED_KEY: &str = "allow_unsandboxed";

/// What the trampoline could enforce, reported on its stderr.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SandboxReport {
    /// Landlock ABI version in effect; `0` means no Landlock at all.
    pub landlock_abi: u32,
}

/// The first stderr line of the trampoline, read back by Ruvi.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReportLine {
    /// The rules apply (as far as the kernel allows) and the program runs.
    Report(SandboxReport),
    /// The trampoline failed; the program does not run.
    Error(String),
}

impl SandboxReport {
    /// The report line, without the newline.
    #[must_use]
    pub fn to_line(self) -> String {
        format!("{REPORT_PREFIX}{LANDLOCK_ABI_KEY}{}", self.landlock_abi)
    }

    /// Reads a trampoline line. `None` when it is not one.
    #[must_use]
    pub fn parse_line(line: &str) -> Option<ReportLine> {
        let rest = line.trim_end().strip_prefix(REPORT_PREFIX)?;
        if let Some(reason) = rest.strip_prefix(ERROR_MARK) {
            return Some(ReportLine::Error(reason.to_owned()));
        }
        let abi = rest.strip_prefix(LANDLOCK_ABI_KEY)?.parse().ok()?;
        Some(ReportLine::Report(Self { landlock_abi: abi }))
    }

    /// Whether the program may run with what the kernel enforced.
    ///
    /// # Errors
    ///
    /// Without Landlock when `policy` requires it: why, and what to do.
    pub fn check(self, policy: &SandboxPolicy, plugin: &str) -> Result<Self, String> {
        if self.landlock_abi == 0 && policy.service {
            return Err("this Linux kernel has no Landlock, and a plugin's service \
                 never runs without it. The `lsm=landlock,...` boot option turns \
                 it on (`:help plugin-service`)"
                .to_owned());
        }
        if self.landlock_abi == 0 && policy.require_landlock {
            let table = plugin_table_label(plugin);
            return Err(format!(
                "this Linux kernel has no Landlock. Install bubblewrap \
                 (`{BUBBLEWRAP_PROGRAM}`), or set `{ALLOW_UNSANDBOXED_KEY} = true` in \
                 {table} to run it anyway (`:help plugin-sandbox`)"
            ));
        }
        Ok(self)
    }

    /// What the user should know about this report, if anything: no
    /// sandbox at all, or what stays open. `layered` says the trampoline
    /// ran inside bubblewrap.
    ///
    /// Without bubblewrap (`layered == false`), Landlock cannot carve out
    /// read-only subpaths under a writable parent directory, so `.git`
    /// (under `project-write`) or the admin directories of the user's
    /// other linked worktrees (under `git-write`) remain writable and are
    /// called out in the warning.
    #[must_use]
    pub fn warning(self, policy: &SandboxPolicy, layered: bool) -> Option<String> {
        if self.landlock_abi == 0 {
            let what = if layered {
                "is isolated by bubblewrap only"
            } else {
                "runs WITHOUT a sandbox"
            };
            return Some(format!(
                "{what}: this Linux kernel has no Landlock \
                 (enable it with the `lsm=landlock,...` boot option)"
            ));
        }
        if layered {
            return None;
        }
        let mut open = vec![
            "Unix sockets (such as the D-Bus session bus and the ssh agent)",
            "UDP",
        ];
        if self.landlock_abi < NETWORK_MIN_LANDLOCK_ABI {
            open.push("TCP (Landlock blocks it from Linux 6.7)");
        }
        let leaked = policy.protected_only_with_bubblewrap();
        if leaked
            .iter()
            .any(|p| p.file_name() == Some(OsStr::new(GIT_DIR)))
        {
            open.push("the project's `.git`");
        } else if !leaked.is_empty() {
            open.push(
                "the git admin files of your other linked worktrees in \
                 `.git/worktrees` (Landlock cannot keep them read-only inside \
                 the writable `worktrees` directory)",
            );
        }
        Some(format!(
            "can still reach {}: install bubblewrap (`{BUBBLEWRAP_PROGRAM}`) \
             with your system package manager to close them",
            open.join(", ")
        ))
    }
}

/// A system where Ruvi has no plugin sandbox (`:help plugin-sandbox`): a
/// plugin starts only when its `[plugin.<name>]` table sets
/// [`ALLOW_UNSANDBOXED_KEY`]. On Linux the trampoline decides instead
/// ([`SandboxReport::check`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unsandboxed {
    /// Native Windows, where WSL gives the Linux sandbox (decision 0006).
    Windows,
    /// Any other system without the sandbox yet, such as macOS.
    Other,
}

impl Unsandboxed {
    /// The system Ruvi runs on, when it has no plugin sandbox. `None` on
    /// Linux, which always has one (a launcher that cannot be built turns
    /// plugins off instead).
    #[must_use]
    pub const fn current() -> Option<Self> {
        if cfg!(target_os = "linux") {
            None
        } else if cfg!(windows) {
            Some(Self::Windows)
        } else {
            Some(Self::Other)
        }
    }

    /// Whether a plugin may start here. `allowed` is the plugin's
    /// [`ALLOW_UNSANDBOXED_KEY`] setting and `plugin` is its table name.
    ///
    /// # Errors
    ///
    /// Without the opt-in: why the plugin does not start, and how to fix it.
    pub fn check(self, allowed: bool, plugin: &str) -> Result<String, String> {
        let table = plugin_table_label(plugin);
        match self {
            Self::Windows if !allowed => Err(format!(
                "was not started: Ruvi has no plugin sandbox on Windows. Run Ruvi \
                 under WSL to get the Linux sandbox, or set \
                 `{ALLOW_UNSANDBOXED_KEY} = true` in {table} to run it \
                 anyway (`:help plugin-sandbox`)"
            )),
            Self::Windows => Ok(format!(
                "runs WITHOUT a sandbox ({ALLOW_UNSANDBOXED_KEY}): it can read and \
                 change everything you can; run Ruvi under WSL to get the Linux \
                 sandbox"
            )),
            Self::Other if !allowed => Err(format!(
                "was not started: Ruvi has no plugin sandbox on this system yet. Set \
                 `{ALLOW_UNSANDBOXED_KEY} = true` in {table} to run it \
                 anyway (`:help plugin-sandbox`)"
            )),
            Self::Other => Ok("runs WITHOUT a sandbox: Ruvi has no plugin sandbox on \
                 this system yet, so it can read and change everything you can \
                 (`:help plugin-sandbox`)"
                .to_owned()),
        }
    }
}

/// Why a plugin that asks for sites can't start here, or `None` when it can:
/// only bubblewrap closes every way around the site filter (decision 0057).
/// `os` is [`Unsandboxed::current`].
#[must_use]
pub fn refuse_sites(launcher: Option<&SandboxLauncher>, os: Option<Unsandboxed>) -> Option<String> {
    if launcher.is_some_and(|launcher| launcher.bubblewrap.is_some()) {
        return None;
    }
    let why = match os {
        None => format!(
            "needs bubblewrap. Install `{BUBBLEWRAP_PROGRAM}` with your system \
             package manager"
        ),
        Some(Unsandboxed::Windows) => "doesn't work on Windows. Run Ruvi under WSL".to_owned(),
        Some(Unsandboxed::Other) => "doesn't work on this system yet".to_owned(),
    };
    Some(format!(
        "was not started: keeping it to the sites you allow {why} (`:help plugin-sites`)"
    ))
}

/// Formats the config table label for `plugin`, avoiding any uninterpolated
/// placeholder when `plugin` is empty.
fn plugin_table_label(plugin: &str) -> String {
    if plugin.is_empty() {
        "its plugin table".to_owned()
    } else {
        format!("its [plugin.{plugin}] table")
    }
}

/// The trampoline error line, without the newline.
#[must_use]
pub fn error_line(reason: &str) -> String {
    format!("{REPORT_PREFIX}{ERROR_MARK}{reason}")
}
