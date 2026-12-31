//! `ruvi --sandbox-exec [rules] -- program args`: the sandbox trampoline.
//!
//! Ruvi starts each plugin through this mode of its own binary. The
//! trampoline applies the rules to itself (Landlock and a system call filter
//! on Linux; they are inherited and cannot be lifted), writes one report line on stderr, and
//! then replaces itself with the program (`exec`), which keeps the rules.
//! Doing this in a fresh process keeps the editor free of `unsafe`
//! `pre_exec` hooks. The rules come from `ruvi_core::sandbox`.

#[cfg(target_os = "linux")]
pub(crate) mod open_files;
#[cfg(target_os = "linux")]
mod priority;
#[cfg(target_os = "linux")]
mod seccomp;
#[cfg(target_os = "linux")]
mod site_bridge;
#[cfg(target_os = "linux")]
mod terminals;

use std::ffi::OsString;
use std::path::Path;

use ruvi_core::sandbox::{SandboxPolicy, error_line};

/// Exit status when the trampoline cannot run the program.
pub const SANDBOX_FAILURE_EXIT: i32 = 125;

/// Runs the trampoline with the arguments after `--sandbox-exec`. Returns
/// only on failure (the program replaces this process), with the exit code.
pub fn run(args: impl IntoIterator<Item = OsString>) -> i32 {
    let command = match SandboxPolicy::parse_args(args) {
        Ok(command) => command,
        Err(err) => return fail(&err.to_string()),
    };
    let files = match backend::program_files(&command.policy) {
        Ok(files) => files,
        Err(reason) => return fail(&reason),
    };
    // Before the rules, which forbid opening a port and starting programs.
    let proxy_port = match backend::open_sites(&command.policy) {
        Ok(port) => port,
        Err(reason) => return fail(&reason),
    };
    match backend::apply(&command.policy, proxy_port) {
        // Nobody reads it for a service's sandbox.
        Ok(_) if files.is_some() => {}
        Ok(report) => eprintln!("{}", report.to_line()),
        Err(reason) => return fail(&reason),
    }
    let for_a_service = files.is_some();
    let err = backend::exec(&command, proxy_port, files);
    if for_a_service {
        // It is in the report, and stderr can be the program's by now.
        return SANDBOX_FAILURE_EXIT;
    }
    // The report line was already written, so this is a second line; it
    // still reaches the plugin log.
    eprintln!(
        "{}",
        error_line(&format!(
            "cannot run {}: {err}",
            command.program.to_string_lossy()
        ))
    );
    SANDBOX_FAILURE_EXIT
}

/// Runs the bridge of the site filter, whose socket is the argument after
/// `--site-bridge`. Returns only on failure, with the exit code.
pub fn run_site_bridge(mut args: impl Iterator<Item = OsString>) -> i32 {
    let socket = args.next().unwrap_or_default();
    match backend::serve_sites(Path::new(&socket)) {
        Ok(()) => SANDBOX_FAILURE_EXIT,
        Err(reason) => fail(&reason),
    }
}

fn fail(reason: &str) -> i32 {
    eprintln!("{}", error_line(reason));
    SANDBOX_FAILURE_EXIT
}

#[cfg(target_os = "linux")]
mod backend {
    use std::fs::File;
    use std::os::fd::AsFd;
    use std::os::unix::process::CommandExt;
    use std::path::Path;

    use landlock::{
        ABI, Access, AccessFs, AccessNet, BitFlags, LandlockStatus, NetPort, PathBeneath, PathFd,
        Ruleset, RulesetAttr, RulesetCreated, RulesetCreatedAttr, Scope,
    };
    use rustix::process::{Resource, Rlimit, getrlimit, setrlimit};
    use ruvi_core::sandbox::{
        ChildRules, SandboxPolicy, SandboxReport, SandboxedCommand, starter_lives,
    };
    use ruvi_protocols::service_sandbox::ProgramFiles;

    use super::site_bridge;
    pub use super::site_bridge::run as serve_sites;

    /// Newest Landlock ABI these rules were written and tested for. Older
    /// kernels get what they support (best effort); newer rights stay
    /// allowed until this is raised.
    const TARGET_ABI: ABI = ABI::V6;
    /// No core dumps: a crashing plugin must not write its memory to disk.
    const CORE_DUMP_LIMIT: u64 = 0;

    /// The files of the program in a sandbox that a service asked for.
    pub fn program_files(policy: &SandboxPolicy) -> Result<Option<ProgramFiles>, String> {
        let files = policy.child.is_some().then(ProgramFiles::receive);
        files
            .transpose()
            .map_err(|e| format!("cannot get the program's files: {e}"))
    }

    /// Starts the way to the policy's sites, if any, and returns its port.
    pub fn open_sites(policy: &SandboxPolicy) -> Result<Option<u16>, String> {
        let port = policy.site_filter.as_deref().map(site_bridge::start);
        port.transpose()
            .map_err(|e| format!("cannot open the way to the plugin's sites: {e}"))
    }

    /// Applies `policy` and the system call filter to this process for good.
    /// The only connection left is to `proxy_port`.
    pub fn apply(policy: &SandboxPolicy, proxy_port: Option<u16>) -> Result<SandboxReport, String> {
        // A service lives longer than the window whose files these are.
        if policy.service || policy.child.is_some() {
            super::open_files::refuse_open_files()?;
            match starter_lives() {
                Ok(true) => {}
                Ok(false) => return Err("the Ruvi that started this is gone".to_owned()),
                Err(err) => return Err(format!("cannot tell whether Ruvi still runs: {err}")),
            }
        }
        no_core_dumps()?;
        // Before the rules, which close `/proc`.
        if let Some(nice) = policy.child.as_ref().and_then(|child| child.limits.nice) {
            super::priority::step_back(nice);
        }
        let all = AccessFs::from_all(TARGET_ABI);
        let execute: BitFlags<AccessFs> = AccessFs::Execute.into();
        let make_sock: BitFlags<AccessFs> = AccessFs::MakeSock.into();
        let read = AccessFs::from_read(TARGET_ABI) & !execute;
        // Strip MakeSock from all default write paths so Unix sockets can only
        // be created under paths explicitly granted via `--listen-local`.
        let write = all & !execute & !make_sock;
        let ruleset = Ruleset::default()
            .handle_access(all)
            .map_err(|e| e.to_string())?
            .scope(Scope::from_all(TARGET_ABI))
            .map_err(|e| e.to_string())?;
        // A sandbox with `loopback` has a network of its own that leads
        // nowhere, made by bubblewrap.
        let ruleset = if policy.child.as_ref().is_some_and(|child| child.loopback) {
            ruleset
        } else {
            ruleset
                .handle_access(AccessNet::from_all(TARGET_ABI))
                .map_err(|e| e.to_string())?
        };
        let mut created = ruleset.create().map_err(|e| e.to_string())?;
        if let Some(port) = proxy_port {
            created = created
                .add_rule(NetPort::new(port, AccessNet::ConnectTcp))
                .map_err(|e| e.to_string())?;
        }
        for (paths, access) in [
            (&policy.read, read),
            (&policy.write, write),
            (&policy.execute, execute),
            (&policy.listen_local, make_sock),
        ] {
            for path in paths {
                created = allow(created, policy, path, access)?;
            }
        }
        if policy.child.as_ref().is_some_and(|child| child.terminals) {
            created = super::terminals::allow(created)?;
        }
        for path in policy.places.keys() {
            match PathFd::new(path) {
                Ok(fd) => check_place(policy, path, &file_of(&fd)?, false)?,
                // Without what keeps it read-only, a path could be writable.
                Err(_) if policy.must_exist(path) => return Err(changed(path)),
                Err(_) => {}
            }
        }
        for path in policy.child.iter().flat_map(|child| &child.read_only) {
            check_read_only(policy, path)?;
        }
        let status = created.restrict_self().map_err(|e| e.to_string())?;
        if !status.no_new_privs {
            return Err("cannot set no_new_privs".to_owned());
        }
        let landlock_abi = match status.landlock {
            LandlockStatus::Available { effective_abi, .. } => effective_abi as u32,
            _ => 0,
        };
        let report =
            SandboxReport { landlock_abi }.check(policy, policy.plugin.as_deref().unwrap_or(""))?;
        super::seccomp::apply()?;
        // Last, so that a tight limit can't stop the rules above.
        if let Some(child) = &policy.child {
            limit(child)?;
        }
        Ok(report)
    }

    /// Adds one allow rule. A path that cannot be opened (missing, no
    /// permission) is skipped: leaving out an allow rule only takes access
    /// away. One that isn't the file the policy was made for ends the start.
    fn allow(
        created: RulesetCreated,
        policy: &SandboxPolicy,
        path: &Path,
        access: BitFlags<AccessFs>,
    ) -> Result<RulesetCreated, String> {
        let Ok(fd) = PathFd::new(path) else {
            return Ok(created);
        };
        let file = file_of(&fd)?;
        let opens = access.contains(AccessFs::ReadFile) || access.contains(AccessFs::MakeSock);
        check_place(policy, path, &file, opens)?;
        // Directory-only rights on a file would make the kernel refuse the
        // rule, so a file gets only the rights files have.
        let is_dir = file.metadata().is_ok_and(|meta| meta.is_dir());
        let access = if is_dir {
            access
        } else {
            access & AccessFs::from_file(TARGET_ABI)
        };
        if access.is_empty() {
            return Ok(created);
        }
        created
            .add_rule(PathBeneath::new(fd, access))
            .map_err(|e| format!("{}: {e}", path.display()))
    }

    /// The same open file, for what the standard library knows about it.
    fn file_of(fd: &PathFd) -> Result<File, String> {
        let copy = fd.as_fd().try_clone_to_owned();
        copy.map(File::from).map_err(|e| e.to_string())
    }

    /// Checks that the open `file` at `path` is the one Ruvi made the policy
    /// for. Inside bubblewrap this also checks what it mounted there. A path
    /// the program may read or change (`opens`) must be known.
    fn check_place(
        policy: &SandboxPolicy,
        path: &Path,
        file: &File,
        opens: bool,
    ) -> Result<(), String> {
        let same = match policy.places.get(path) {
            Some(place) => place.is(file).map_err(|e| e.to_string())?,
            None => !opens || SandboxPolicy::is_system(path),
        };
        if same { Ok(()) } else { Err(changed(path)) }
    }

    /// Checks that `path` is the protected file or folder, mounted read-only.
    fn check_read_only(policy: &SandboxPolicy, path: &Path) -> Result<(), String> {
        let file = file_of(&PathFd::new(path).map_err(|_| changed(path))?)?;
        check_place(policy, path, &file, true)?;
        let mount = rustix::fs::fstatvfs(&file).map_err(|e| e.to_string())?;
        if mount.f_flag.contains(rustix::fs::StatVfsMountFlags::RDONLY) {
            Ok(())
        } else {
            Err(format!("{} is not read-only", path.display()))
        }
    }

    fn changed(path: &Path) -> String {
        format!("{} is no longer the same folder or file", path.display())
    }

    fn no_core_dumps() -> Result<(), String> {
        let limit = Rlimit {
            current: Some(CORE_DUMP_LIMIT),
            maximum: Some(CORE_DUMP_LIMIT),
        };
        setrlimit(Resource::Core, limit).map_err(|e| format!("cannot limit core dumps: {e}"))
    }

    /// Applies the resource limits of a service's sandbox. They never raise
    /// one that is already there.
    fn limit(child: &ChildRules) -> Result<(), String> {
        let limits = &child.limits;
        for (resource, limit) in [
            (Resource::Cpu, limits.cpu_seconds),
            (Resource::Fsize, limits.file_bytes),
            (Resource::Nofile, limits.open_files),
            (Resource::As, limits.address_space_bytes),
        ] {
            let Some(limit) = limit else { continue };
            let most = getrlimit(resource).maximum;
            let limit = Some(most.map_or(limit, |most| most.min(limit)));
            let both = Rlimit {
                current: limit,
                maximum: limit,
            };
            setrlimit(resource, both).map_err(|e| format!("cannot set a limit: {e}"))?;
        }
        Ok(())
    }

    /// Replaces this process with the program. Returns only on failure.
    pub fn exec(
        run: &SandboxedCommand,
        proxy_port: Option<u16>,
        files: Option<ProgramFiles>,
    ) -> std::io::Error {
        let mut command = std::process::Command::new(&run.program);
        if let Some(port) = proxy_port {
            site_bridge::set_proxy(&mut command, port);
        }
        if let Some(child) = &run.policy.child {
            command.envs(&child.env);
        }
        command.args(&run.args);
        match files {
            Some(files) => files.exec(&mut command),
            None => command.exec(),
        }
    }
}

#[cfg(not(target_os = "linux"))]
mod backend {
    use std::convert::Infallible;
    use std::path::Path;

    use ruvi_core::sandbox::{SandboxPolicy, SandboxReport, SandboxedCommand};

    const UNAVAILABLE: &str = "the sandbox is not available on this system";

    /// No backend on this system yet (macOS comes in its own change; on
    /// Windows the sandbox is WSL, decision 0006).
    pub fn apply(_policy: &SandboxPolicy, _port: Option<u16>) -> Result<SandboxReport, String> {
        Err(UNAVAILABLE.to_owned())
    }

    /// `apply` refuses to go on.
    #[expect(clippy::unnecessary_wraps, reason = "the Linux backend can fail")]
    pub fn program_files(_policy: &SandboxPolicy) -> Result<Option<Infallible>, String> {
        Ok(None)
    }

    /// `apply` refuses to go on.
    #[expect(clippy::unnecessary_wraps, reason = "the Linux backend can fail")]
    pub fn open_sites(_policy: &SandboxPolicy) -> Result<Option<u16>, String> {
        Ok(None)
    }

    pub fn serve_sites(_socket: &Path) -> Result<(), String> {
        Err(UNAVAILABLE.to_owned())
    }

    pub fn exec(
        _run: &SandboxedCommand,
        _port: Option<u16>,
        _files: Option<Infallible>,
    ) -> std::io::Error {
        std::io::Error::other(UNAVAILABLE)
    }
}
