//! Answers the requests of the windows, each on a thread of its own: a disk
//! that hangs or a service that never gets ready holds up nobody else.

use std::ffi::OsStr;
use std::fs::File;
use std::io::{self, PipeReader, Read as _};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ruvi_core::packages::PackageError;
use ruvi_core::packages::manager::Manager;
use ruvi_core::persistence::{create_private_dir, write_private_transient};
use ruvi_core::plugin_env::plugin_env;
use ruvi_core::sandbox::{
    BUBBLEWRAP_PROGRAM, SandboxLauncher, ServiceBubblewrap, ServiceGrants, Trampoline,
    find_system_program, limiter,
};
use ruvi_plugin_sdk::services::SERVICES_ENV;
use ruvi_protocols::plugin::{ServiceStartResult, ServiceState};
use ruvi_protocols::service_sandbox::SandboxBroker;
use ruvi_protocols::sign_in_port::SignInPorts;

use super::internet::Internet;
use super::request::{Reply, Request, StartParams, send};
use super::server::note;
use super::table::{Claim, Slot, Table};
use super::work::{self, Failed, Job, WorkLimits};
use super::{Env, Started};
use crate::config::XdgPaths;
use crate::service::{Found, Services, explain, with_disk};

/// How long after a service had to be gone Ruvi still waits for it.
const MARGIN: Duration = Duration::from_secs(5);
/// How long a window may take to read an answer.
const ANSWER_LIMIT: Duration = Duration::from_secs(5);

/// What every request needs.
#[derive(Debug)]
pub(super) struct Answers {
    pub paths: XdgPaths,
    /// The folder of the services' sockets.
    pub sockets: PathBuf,
    /// The copy of this program that starts every sandbox.
    pub program: PathBuf,
    pub table: Arc<Table>,
    pub limits: WorkLimits,
}

/// What a service starts with, made before it has a thread.
struct Prepared {
    job: Job,
    /// File name of its program.
    name: String,
    log: PathBuf,
}

impl Answers {
    /// Answers `request` on a thread of its own.
    pub(super) fn spawn(self: &Arc<Self>, stream: UnixStream, request: Request) -> io::Result<()> {
        let asked = self.table.enter();
        let answers = Arc::clone(self);
        let thread = std::thread::Builder::new().name("services-answer".to_owned());
        thread.spawn(move || {
            let _asked = asked;
            let done = stream
                .set_nonblocking(false)
                .and_then(|()| stream.set_write_timeout(Some(ANSWER_LIMIT)))
                .and_then(|()| match request {
                    Request::Start(params) => send(&stream, &answers.start(&params)),
                    Request::Hold { plugin } => answers.hold(&stream, &plugin),
                });
            if let Err(err) = done {
                note(&format!("cannot answer a window: {err}"));
            }
        })?;
        Ok(())
    }

    /// Keeps the services of `plugin` off until the window closes `stream`.
    fn hold(&self, mut stream: &UnixStream, plugin: &str) -> io::Result<()> {
        let end = Instant::now() + self.limits.end + MARGIN;
        let Some(_hold) = self.table.hold(plugin, end) else {
            return send(stream, &Reply::Refused("it didn't end".to_owned()));
        };
        send(stream, &Reply::Held)?;
        stream.set_read_timeout(None)?;
        stream.read(&mut [0]).map(drop)
    }

    fn start(&self, params: &StartParams) -> Reply {
        match self.try_start(params) {
            Ok(started) => Reply::Runs(started),
            Err(reason) => Reply::Refused(reason),
        }
    }

    fn try_start(&self, params: &StartParams) -> Result<Started, String> {
        let plugin = params.plugin.as_str();
        let end = Instant::now() + self.limits.end + self.limits.ready + MARGIN;
        let env = params.env();
        loop {
            let (services, params) = (Services::new(self.paths.clone()), params.clone());
            let path_var = search_path(&env).map(OsStr::to_owned);
            let (project, found) = with_disk(move || {
                let opened = params.project()?;
                let project = folder_name(opened.real());
                let found = services.find(&params.plugin, &opened, path_var.as_deref())?;
                Ok((project, found))
            })?;
            let key = (plugin.to_owned(), found.access.folders.key().to_owned());
            let claim = self
                .table
                .claim(&key, &found.service.version, &found.access);
            match claim.map_err(|err| err.to_string())? {
                Claim::Runs(update_pending) => {
                    return Ok(Started {
                        result: ServiceStartResult {
                            state: ServiceState::Running,
                            update_pending,
                        },
                        told: self.table.take_end(&key),
                    });
                }
                Claim::Held => return Err("its plugin is being removed".to_owned()),
                Claim::Quitting => return Err("Ruvi is quitting its services".to_owned()),
                // Then everything is read again: the wait can be long.
                Claim::Busy if self.table.settle(&key, end) => {}
                Claim::Busy => return Err("the one that ran before is still ending".to_owned()),
                Claim::Free(slot, ends) => {
                    slot.named(&project);
                    let told = self.table.take_end(&key);
                    let name = found.name();
                    if let Err(why) = self.launch(found, env, slot, ends) {
                        let exceeded = self.table.take_end(&key);
                        return Err(exceeded.map_or(why, |what| format!("{name} {what}")));
                    }
                    return Ok(Started {
                        result: ServiceStartResult {
                            state: ServiceState::Started,
                            update_pending: false,
                        },
                        told,
                    });
                }
            }
        }
    }

    /// Starts the service in `slot` and waits until it takes connections.
    fn launch(&self, found: Found, env: Env, slot: Slot, ends: PipeReader) -> Result<(), String> {
        self.prune(slot.plugin());
        let start = Start {
            sockets: self.sockets.clone(),
            program: self.program.clone(),
            paths: self.paths.clone(),
            limits: self.limits,
        };
        // If the disk hangs, the slot goes free with this thread.
        let prepared = with_disk(move || start.prepare(&found, env, slot, ends))?;
        let Prepared { job, name, log } = prepared;
        let told = work::start(job).map_err(|err| format!("cannot start {name}: {err}"))?;
        // The thread always says how it went, and has a limit for it.
        let failed = match told.recv() {
            Ok(Ok(())) => return Ok(()),
            Ok(Err(failed)) => failed,
            Err(_) => return Err(format!("Ruvi failed to run {name}")),
        };
        Err(match failed {
            Failed::System(err) => format!("cannot run {name}: {err}"),
            Failed::Ended(status) => explain(&log, &format!("{name} ended right away ({status})")),
            Failed::Silent(limit) => {
                let seconds = limit.as_secs();
                let what = format!("{name} did not answer in {seconds} s, so Ruvi ended it");
                explain(&log, &what)
            }
            Failed::Removed => "its plugin is being removed".to_owned(),
        })
    }

    /// Deletes the versions nothing runs any more. When it can't, the next
    /// start does.
    fn prune(&self, plugin: &str) {
        let dirs = crate::packages::dirs(&self.paths);
        let (grammars, servers) = Default::default();
        let running = self.table.versions(plugin);
        let pruned = Manager::open(&dirs, &grammars, &servers, false)
            .and_then(|manager| manager.prune_services(plugin, &running));
        match pruned {
            Ok(()) | Err(PackageError::Busy) => {}
            Err(err) => note(&format!("{plugin}: {err}")),
        }
    }
}

/// The last part of `folder`, or all of it.
fn folder_name(folder: &Path) -> String {
    let name = folder.file_name().unwrap_or(folder.as_os_str());
    name.to_string_lossy().into_owned()
}

/// Where a service starts.
struct Start {
    sockets: PathBuf,
    program: PathBuf,
    paths: XdgPaths,
    limits: WorkLimits,
}

impl Start {
    /// Makes the sandbox of `found`: its rules, its sockets and what answers
    /// its requests. Nothing starts without a bubblewrap that is safe.
    fn prepare(
        &self,
        found: &Found,
        env: Env,
        slot: Slot,
        ends: PipeReader,
    ) -> Result<Prepared, String> {
        let name = found.name();
        let bubblewrap = bubblewrap(&env)?;
        let folders = &found.access.folders;
        let sockets = folders.sockets(&self.sockets, slot.plugin());
        let sockets = sockets.map_err(|err| err.to_string())?;
        let mut never = Vec::new();
        for folder in [&sockets.client, &sockets.inside].map(|socket| socket.parent()) {
            let folder = folder.ok_or("its sockets have no folder")?;
            create_private_dir(folder).map_err(|err| format!("{}: {err}", folder.display()))?;
            never.push(folder.to_path_buf());
        }
        let mut policy = found.prepare()?;
        let refused = |err: ruvi_core::sandbox::Refused| err.to_string();
        // The service's own socket, and not the one of the windows.
        policy.show(&never[1]).map_err(refused)?;
        let grants = ServiceGrants::new(&policy, &never).map_err(refused)?;
        let internet = Internet::open(found, &never[1], &self.paths)
            .map_err(|err| format!("cannot open the way to its sites: {err}"))?;
        policy.site_filter = internet.as_ref().map(|way| way.socket().to_path_buf());
        let live = internet.as_ref().map(Internet::sites).unwrap_or_default();
        let sign_ins = SignInPorts::new(found.access.sign_in, live)
            .map_err(|err| format!("cannot answer its requests: {err}"))?;

        let launcher = SandboxLauncher {
            trampoline: self.program.clone(),
            bubblewrap: Some(bubblewrap.path().to_path_buf()),
            // The trial made a sandbox with it.
            blocks_userns: true,
            is_limited: true,
        };
        let command = &found.service.command;
        let mut line = launcher
            .service_command_line(&policy, &command.program)
            .ok_or("Ruvi found no sandbox for it")?;
        line.extend(command.args.iter().map(Into::into));

        let mut env = plugin_env(env, &found.access.env);
        let own = found.access.vars();
        env.extend(
            own.into_iter()
                .map(|(name, value)| (name.into(), value.into())),
        );
        env.push((SERVICES_ENV.into(), sockets.inside.clone().into()));

        let trampoline = Trampoline::open(&self.program).map_err(|err| err.to_string())?;
        let broker = SandboxBroker::new(bubblewrap, trampoline, grants)
            .map_err(|err| format!("cannot answer its requests: {err}"))?;
        let log =
            self.paths
                .state_dir
                .join(format!("{}-{}-service.log", slot.plugin(), folders.key()));
        let written = write_private_transient(&log, b"")
            .and_then(|()| File::options().append(true).open(&log))
            .map_err(|err| format!("cannot write {}: {err}", log.display()))?;
        let most = found.access.limits;
        let scope = limiter().map(|limiter| limiter.scope(slot.plugin(), most, &found.access.env));
        if let Err(why) = &scope {
            note(&format!("{name}: no limit of memory and processor: {why}"));
        }
        let job = Job {
            line,
            env,
            most,
            scope: scope.ok(),
            log: written,
            sockets,
            broker,
            sign_ins: Arc::new(sign_ins),
            internet,
            slot,
            ends,
            limits: self.limits,
        };
        Ok(Prepared { job, name, log })
    }
}

/// The system's bubblewrap, tried right now.
fn bubblewrap(env: &Env) -> Result<ServiceBubblewrap, String> {
    let found = find_system_program(BUBBLEWRAP_PROGRAM, search_path(env)).ok_or(
        "a service runs only in bubblewrap, and this system has none that only root can change. \
         Install it with your system's package manager",
    )?;
    ServiceBubblewrap::check(&found).map_err(|err| err.to_string())
}

/// Where `env` says that programs are.
fn search_path(env: &Env) -> Option<&OsStr> {
    let found = env.iter().find(|(name, _)| name == "PATH");
    found.map(|(_, value)| value.as_os_str())
}
