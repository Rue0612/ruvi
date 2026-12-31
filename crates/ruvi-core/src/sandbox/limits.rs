//! How much memory and processor a plugin may use (decision 0144): all of its
//! processes together, in a control group that the user's systemd makes.
//!
//! `systemd-run --scope` joins the group and then becomes the sandbox, so
//! nothing of a plugin ever runs outside its limits. The group is out of the
//! plugin's reach.

use std::ffi::{OsStr, OsString};
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use super::{PROGRAM_SEPARATOR, find_system_program};
use crate::timed::run_writer_until;

const SYSTEMD_RUN: &str = "systemd-run";
const SYSTEMCTL: &str = "systemctl";
/// Takes the way to systemd out of the plugin's environment.
const ENV_PROGRAM: &str = "env";
const SHELL: &str = "/bin/sh";
const USER_FLAG: &str = "--user";
/// Where systemd's socket is. The only variable its programs get from Ruvi.
const RUNTIME_DIR_VAR: &str = "XDG_RUNTIME_DIR";
/// Processes and threads of one plugin, so that it can't use up those of the
/// user. The harness has a few hundred at its busiest.
const MOST_TASKS: u32 = 2048;
/// systemd counts the processor in hundredths of a core.
const PERCENT_OF_A_CORE: u32 = 100;
/// How long one of systemd's programs may take.
const ANSWER_LIMIT: Duration = Duration::from_secs(5);
/// The most that is read of what they say.
const MOST_OUTPUT: u64 = 16 * 1024;
/// systemd hears of the end of a group a moment after Ruvi does.
const END_LIMIT: Duration = Duration::from_secs(1);
const END_PAUSE: Duration = Duration::from_millis(20);
/// systemd's word for a group that the kernel ended for its memory.
const OUT_OF_MEMORY: &str = "Result=oom-kill";
/// The states of a group that still has processes.
const AT_WORK: [&str; 2] = ["ActiveState=active", "ActiveState=deactivating"];

/// The limits of the trial, and what the kernel then says about its group.
const TRIAL: Limits = Limits::new(64, 1);
const TRIAL_SCRIPT: &str = "IFS=: read -r _ _ group </proc/self/cgroup && cd \"/sys/fs/cgroup$group\" && cat memory.max cpu.max";
const TRIAL_ANSWER: &str = "67108864\n100000 100000";

/// The most that one plugin, or its service, may use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Memory, in units of 1024 * 1024 bytes.
    pub memory_mb: NonZeroU32,
    /// Processor time, in cores.
    pub cpu_cores: NonZeroU32,
}

impl Limits {
    /// Of a plugin without `memory_mb` and `cpu_cores`.
    pub const PLUGIN: Self = Self::new(256, 1);
    /// Of a service without them.
    pub const SERVICE: Self = Self::new(1024, 2);

    const fn new(memory_mb: u32, cpu_cores: u32) -> Self {
        match (NonZeroU32::new(memory_mb), NonZeroU32::new(cpu_cores)) {
            (Some(memory_mb), Some(cpu_cores)) => Self {
                memory_mb,
                cpu_cores,
            },
            _ => panic!("a limit of nothing"),
        }
    }

    /// These, with what the user set in their place.
    #[must_use]
    pub fn or(self, memory_mb: Option<NonZeroU32>, cpu_cores: Option<NonZeroU32>) -> Self {
        Self {
            memory_mb: memory_mb.unwrap_or(self.memory_mb),
            cpu_cores: cpu_cores.unwrap_or(self.cpu_cores),
        }
    }

    /// What a plugin did that ran out of memory, after its name.
    #[must_use]
    pub fn exceeded(&self) -> String {
        format!(
            "used more than its {} MB of memory and was stopped (`:help plugin-limits`)",
            self.memory_mb
        )
    }
}

/// The way to the user's systemd, which was tried and enforces limits.
#[derive(Clone, Debug)]
pub struct Limiter {
    run: PathBuf,
    ctl: PathBuf,
    env: PathBuf,
    runtime_dir: OsString,
}

/// The one of this process, tried the first time only. That takes a moment.
///
/// # Errors
/// Why plugins have no limits here, for the user.
pub fn limiter() -> Result<&'static Limiter, &'static str> {
    static FOUND: OnceLock<Result<Limiter, String>> = OnceLock::new();
    FOUND
        .get_or_init(|| {
            let path = std::env::var_os("PATH");
            Limiter::find(path.as_deref(), std::env::var_os(RUNTIME_DIR_VAR))
        })
        .as_ref()
        .map_err(String::as_str)
}

impl Limiter {
    fn find(path_var: Option<&OsStr>, runtime_dir: Option<OsString>) -> Result<Self, String> {
        let program =
            |name| find_system_program(name, path_var).ok_or_else(|| format!("there is no {name}"));
        let limiter = Self {
            run: program(SYSTEMD_RUN)?,
            ctl: program(SYSTEMCTL)?,
            env: program(ENV_PROGRAM)?,
            runtime_dir: runtime_dir.ok_or_else(|| format!("{RUNTIME_DIR_VAR} is not set"))?,
        };
        limiter.try_out()?;
        Ok(limiter)
    }

    /// Runs a program with limits, which reads them back from the kernel:
    /// systemd only warns about one that it can't set.
    fn try_out(&self) -> Result<(), String> {
        let scope = self.scope("trial", TRIAL, &[]);
        let line = scope.wrap([SHELL, "-c", TRIAL_SCRIPT].map(OsString::from));
        let said = self.ask(Path::new(&line[0]), &line[1..])?;
        if said.trim() == TRIAL_ANSWER {
            Ok(())
        } else {
            Err(format!("systemd does not set them: {}", said.trim()))
        }
    }

    /// A new group for `plugin`, made when what [`Scope::wrap`] gives starts.
    /// `env` names the variables that the user lets the plugin have.
    #[must_use]
    pub fn scope(&self, plugin: &str, limits: Limits, env: &[String]) -> Scope {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        Scope {
            limiter: self.clone(),
            unit: format!("ruvi-{plugin}-{}-{count}.scope", std::process::id()),
            limits,
            keeps_var: env.iter().any(|name| name == RUNTIME_DIR_VAR),
        }
    }

    /// Runs one of systemd's programs and returns all that it says.
    fn ask(&self, program: &Path, args: &[OsString]) -> Result<String, String> {
        let mut command = Command::new(program);
        command
            .args(args)
            .env_clear()
            .env(RUNTIME_DIR_VAR, &self.runtime_dir)
            .current_dir("/");
        let end = Instant::now() + ANSWER_LIMIT;
        let (_, said) = run_writer_until(command, Vec::new(), MOST_OUTPUT, end)
            .map_err(|err| format!("{}: {err}", program.display()))?;
        Ok(String::from_utf8_lossy(&said).into_owned())
    }
}

/// The control group of one start of a plugin.
#[derive(Clone, Debug)]
pub struct Scope {
    limiter: Limiter,
    unit: String,
    limits: Limits,
    /// Whether the plugin may have [`Scope::var`] too.
    keeps_var: bool,
}

impl Scope {
    /// The variable that the program of [`Self::wrap`] needs. It takes it away
    /// again before `line` runs, unless the user lets the plugin have it.
    #[must_use]
    pub fn var(&self) -> (&'static str, &OsStr) {
        (RUNTIME_DIR_VAR, &self.limiter.runtime_dir)
    }

    /// The command that runs `line` in the group.
    #[must_use]
    pub fn wrap(&self, line: impl IntoIterator<Item = OsString>) -> Vec<OsString> {
        let Limits {
            memory_mb,
            cpu_cores,
        } = self.limits;
        let quota = u64::from(cpu_cores.get()) * u64::from(PERCENT_OF_A_CORE);
        let mut all = vec![self.limiter.run.clone().into_os_string()];
        all.extend([USER_FLAG, "--scope", "--quiet"].map(OsString::from));
        // Otherwise systemd would read a `$` in the arguments as a variable.
        all.push("--expand-environment=no".into());
        // Its own would be the whole command, in the system's log.
        all.push("--description=A plugin of Ruvi".into());
        all.push(format!("--unit={}", self.unit).into());
        for property in [
            format!("MemoryMax={memory_mb}M"),
            // Going to the disk would slow the whole computer down instead.
            "MemorySwapMax=0".to_owned(),
            format!("TasksMax={MOST_TASKS}"),
            format!("CPUQuota={quota}%"),
            // All of its processes, not only the largest.
            "OOMPolicy=kill".to_owned(),
        ] {
            all.push(format!("--property={property}").into());
        }
        all.push(PROGRAM_SEPARATOR.into());
        if !self.keeps_var {
            all.push(self.limiter.env.clone().into());
            all.extend(["-u", RUNTIME_DIR_VAR].map(OsString::from));
        }
        all.extend(line);
        all
    }

    /// Whether the kernel ended the group because it was out of memory. For a
    /// plugin that has ended: it waits a moment for systemd to know.
    #[must_use]
    pub fn ran_out_of_memory(&self) -> bool {
        let end = Instant::now() + END_LIMIT;
        let ctl = |args: &[&str]| {
            let args: Vec<_> = std::iter::once(USER_FLAG)
                .chain(args.iter().copied())
                .chain([self.unit.as_str()])
                .map(OsString::from)
                .collect();
            self.limiter.ask(&self.limiter.ctl, &args)
        };
        while let Ok(said) = ctl(&["show", "--property=Result,ActiveState"]) {
            let has = |line: &str| said.lines().any(|said| said == line);
            if has(OUT_OF_MEMORY) {
                // systemd keeps one that failed until somebody has seen it.
                let _ = ctl(&["reset-failed"]);
                return true;
            }
            if !AT_WORK.iter().any(|state| has(state)) || Instant::now() >= end {
                break;
            }
            std::thread::sleep(END_PAUSE);
        }
        false
    }
}

#[cfg(all(test, target_os = "linux"))]
#[path = "limits_tests.rs"]
mod tests;
