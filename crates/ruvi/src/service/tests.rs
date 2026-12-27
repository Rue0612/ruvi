//! What `service/start` may run, when it asks, and what it reports. The
//! "service" is this test binary run again ([`probe`]): it does what the
//! installed file says, so a test knows which file ran and with what.

use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ruvi_core::packages::manager::{Kind, Outcome};
use ruvi_core::packages::plugins::PluginSpec;
use ruvi_core::packages::servers::ServerCatalog;
use ruvi_core::packages::{Catalog, manager::Manager};
use ruvi_protocols::plugin::ServiceState;
use tempfile::TempDir;

use super::*;

#[path = "../../../test-support/needs.rs"]
pub(crate) mod needs;

use needs::{Need, available};

const PLUGIN: &str = "demo";
const URL: &str = "https://example.com/demo";
const REV: &str = "0123456789012345678901234567890123456789";
/// Ends the arguments of the test binary, so that [`probe`] knows its own.
const PROBE_ARGS: &str = "probe-args";
/// How long a service whose test failed lives.
const PROBE_LIFE: Duration = Duration::from_secs(20);
const TICK: Duration = Duration::from_millis(10);

/// The `[service]` of a plugin whose files are beside `bin/demo`.
pub(crate) const SERVICE_TABLES: &str = r#"
[service]
command = ["demod", "serve"]
stop = ["demod", "stop"]
socket = "daemon.sock"

[service.files.demod]
x86_64-linux = "demod-x86_64-linux"
aarch64-linux = "demod-aarch64-linux"
aarch64-macos = "demod-aarch64-macos"
x86_64-macos = "demod-x86_64-macos"
"#;

const MANIFEST: &str = r#"
[plugin]
name = "demo"
version = "0.1.0"
protocol = 1

[run]
command = ["bin/demo"]

[permissions]
request = ["service"]
"#;

/// Not a test of its own: with [`PROBE_ARGS`], this process is the service.
/// Its file's first line says what it does, the second where.
#[test]
fn probe() {
    let args: Vec<String> = std::env::args().collect();
    let Some(at) = args.iter().position(|arg| arg == PROBE_ARGS) else {
        return;
    };
    let [program, command] = &args[at + 1..] else {
        panic!("a program and its command");
    };
    let text = fs::read_to_string(program).unwrap();
    let (what, dir) = text.trim().split_once('\n').unwrap();
    let dir = Path::new(dir);
    let seen: Vec<String> = std::env::vars().map(|(k, v)| format!("{k}={v}")).collect();
    let cwd = std::env::current_dir().unwrap();
    fs::write(dir.join("env"), seen.join("\n")).unwrap();
    fs::write(dir.join("cwd"), cwd.display().to_string()).unwrap();
    note(dir, command);
    match (command.as_str(), what) {
        ("stop", "stuck") => {
            eprintln!("two agents are busy");
            std::process::exit(1);
        }
        ("stop", _) => fs::write(dir.join("quit"), "").unwrap(),
        (_, "dies") => {
            eprintln!("cannot read config.toml\u{1b}[31m");
            std::process::exit(3);
        }
        (_, "silent") => live(dir),
        _ => {
            let _ = fs::remove_file(dir.join("daemon.sock"));
            let _socket = UnixListener::bind(dir.join("daemon.sock")).unwrap();
            live(dir);
        }
    }
    std::process::exit(0);
}

fn note(dir: &Path, command: &str) {
    use std::io::Write as _;
    let runs = fs::File::options()
        .create(true)
        .append(true)
        .open(dir.join("runs"));
    writeln!(runs.unwrap(), "{command} {}", std::process::id()).unwrap();
}

fn live(dir: &Path) {
    let end = Instant::now() + PROBE_LIFE;
    while Instant::now() < end && dir.is_dir() && !dir.join("quit").exists() {
        std::thread::sleep(TICK);
    }
}

/// Services of the plugins in `paths` that run [`probe`].
pub(crate) fn probe_services(paths: XdgPaths) -> Services {
    let launcher = [
        std::env::current_exe().unwrap().into_os_string(),
        "service::tests::probe".into(),
        "--exact".into(),
        "--nocapture".into(),
        PROBE_ARGS.into(),
    ];
    Services::with_launcher(paths, launcher.into())
}

/// Writes the program `demod` into `bin`: a service that does `what` and
/// keeps its files in `data`.
pub(crate) fn write_program(bin: &Path, what: &str, data: &Path) {
    let program = bin.join("demod");
    fs::create_dir_all(bin).unwrap();
    fs::write(&program, format!("{what}\n{}\n", data.display())).unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
}

struct Rig {
    /// Deleted at the end.
    _tmp: TempDir,
    services: Services,
}

impl Rig {
    /// The plugin installed, with a service that does `what`.
    fn new(what: &str) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path();
        let paths = XdgPaths::from_dirs(base.join("config"), base.join("data"), base.join("state"));
        let services = probe_services(paths);
        let rig = Self {
            _tmp: tmp,
            services,
        };
        rig.install(what, URL, REV);
        fs::create_dir_all(rig.data()).unwrap();
        rig
    }

    fn data(&self) -> PathBuf {
        self.services.paths.plugin_data_dir(PLUGIN)
    }

    fn install(&self, what: &str, url: &str, rev: &str) {
        let package = self.services.paths.plugins_dir().join(PLUGIN);
        write_program(&package.join("source/bin"), what, &self.data());
        let installed =
            format!("format = 1\nname = \"{PLUGIN}\"\nurl = \"{url}\"\nrev = \"{rev}\"\n");
        fs::write(package.join("installed.toml"), installed).unwrap();
        let manifest = format!("{MANIFEST}{SERVICE_TABLES}");
        fs::write(package.join("source/ruvi-plugin.toml"), manifest).unwrap();
    }

    fn start(&self) -> Result<Start, String> {
        self.services.start(PLUGIN, &[])
    }

    fn state(&self) -> (ServiceState, bool) {
        match self.start() {
            Ok(Start::Ready(result)) => (result.state, result.update_pending),
            other => panic!("not started: {other:?}"),
        }
    }

    fn allow(&self) {
        self.services.allow(PLUGIN, URL).unwrap();
    }

    fn runs(&self) -> Vec<String> {
        let text = fs::read_to_string(self.data().join("runs")).unwrap_or_default();
        text.lines()
            .map(|l| l.split(' ').next().unwrap().to_owned())
            .collect()
    }

    fn remove(&self) -> Outcome {
        let dirs = crate::packages::dirs(&self.services.paths);
        let (grammars, servers) = (Catalog::default(), ServerCatalog::default());
        let manager = Manager::open(&dirs, &grammars, &servers, true).unwrap();
        let names = [PLUGIN.to_owned()];
        let specs = [PluginSpec::default()];
        let report = self.services.remove(&manager, Kind::Plugin, &names, &specs);
        report.unwrap().changes.remove(0).outcome
    }

    fn is_installed(&self) -> bool {
        self.services.paths.plugins_dir().join(PLUGIN).is_dir()
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = fs::write(self.data().join("quit"), "");
    }
}

macro_rules! need_sockets {
    () => {
        if !available(&[Need::UnixSocket]) {
            return;
        }
    };
}

#[test]
fn nothing_starts_before_the_user_said_yes() {
    let rig = Rig::new("listens");
    let Ok(Start::Ask(question)) = rig.start() else {
        panic!("it must ask");
    };
    assert_eq!((&*question.program, &*question.url), ("demod", URL));
    assert_eq!(rig.runs(), [""; 0]);
}

#[test]
fn a_yes_starts_the_command_of_the_manifest_once() {
    need_sockets!();
    let rig = Rig::new("listens");
    rig.allow();
    assert_eq!(rig.state(), (ServiceState::Started, false));
    assert_eq!(rig.state(), (ServiceState::Running, false));
    assert_eq!(rig.runs(), ["serve"]);
}

#[test]
fn two_windows_start_one() {
    need_sockets!();
    let rig = Rig::new("listens");
    rig.allow();
    let mut states = std::thread::scope(|scope| {
        let windows = [(); 4].map(|()| scope.spawn(|| rig.state().0));
        windows.map(|window| window.join().unwrap())
    });
    states.sort_by_key(|state| *state != ServiceState::Started);
    assert_eq!(states[0], ServiceState::Started);
    assert_eq!(states[1..], [ServiceState::Running; 3]);
    assert_eq!(rig.runs(), ["serve"]);
}

#[test]
fn another_repository_or_plugin_asks_again() {
    let rig = Rig::new("listens");
    rig.allow();
    rig.services.allow("other", "https://evil.example").unwrap();
    rig.install("listens", "https://evil.example", REV);
    assert!(matches!(rig.start(), Ok(Start::Ask(q)) if q.url == "https://evil.example"));
    assert_eq!(rig.runs(), [""; 0]);
}

#[test]
fn a_broken_list_of_yeses_is_no_yes() {
    let rig = Rig::new("listens");
    rig.allow();
    fs::write(rig.services.allowed_file(), "not toml [").unwrap();
    assert!(matches!(rig.start(), Ok(Start::Ask(_))));
}

#[test]
fn the_yes_of_one_plugin_keeps_the_others() {
    let rig = Rig::new("listens");
    rig.allow();
    rig.services.allow("other", URL).unwrap();
    rig.services.forget("other").unwrap();
    assert!(rig.services.is_allowed(PLUGIN, URL));
    assert!(!rig.services.is_allowed("other", URL));
    let mode = fs::metadata(rig.services.allowed_file())
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn the_service_gets_the_short_environment_and_no_project_folder() {
    need_sockets!();
    let rig = Rig::new("listens");
    rig.allow();
    rig.state();
    let env = fs::read_to_string(rig.data().join("env")).unwrap();
    // Cargo sets it for this test, so an inherited environment has it.
    assert!(std::env::var_os("CARGO_MANIFEST_DIR").is_some());
    assert!(!env.contains("CARGO_MANIFEST_DIR"), "{env}");
    assert!(env.lines().any(|line| line.starts_with("PATH=")), "{env}");
    assert_eq!(fs::read_to_string(rig.data().join("cwd")).unwrap(), "/");
}

#[test]
fn the_user_can_pass_one_more_variable() {
    need_sockets!();
    let rig = Rig::new("listens");
    rig.allow();
    let extra = ["CARGO_MANIFEST_DIR".to_owned()];
    rig.services.start(PLUGIN, &extra).unwrap();
    let env = fs::read_to_string(rig.data().join("env")).unwrap();
    assert!(env.contains("CARGO_MANIFEST_DIR="), "{env}");
}

#[test]
fn a_service_that_dies_says_why_and_where_the_log_is() {
    let rig = Rig::new("dies");
    rig.allow();
    let message = rig.start().unwrap_err();
    let log = rig.services.log_file(PLUGIN);
    assert!(message.contains("demod ended right away"), "{message}");
    assert!(message.contains("cannot read config.toml"), "{message}");
    assert!(message.contains(&*log.to_string_lossy()), "{message}");
    assert!(!message.contains('\u{1b}'), "{message:?}");
    let mode = fs::metadata(&log).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn the_log_starts_anew() {
    let rig = Rig::new("dies");
    rig.allow();
    for _ in 0..2 {
        rig.start().unwrap_err();
    }
    let log = fs::read_to_string(rig.services.log_file(PLUGIN)).unwrap();
    assert_eq!(log.matches("cannot read").count(), 1, "{log}");
}

#[test]
fn a_service_that_never_answers_is_ended() {
    let mut rig = Rig::new("silent");
    rig.services.limits.answer = Duration::from_millis(1_500);
    rig.allow();
    let message = rig.start().unwrap_err();
    assert!(message.contains("did not answer"), "{message}");
    let runs = fs::read_to_string(rig.data().join("runs")).unwrap();
    let pid = runs.trim().split(' ').next_back().unwrap().parse().unwrap();
    let pid = rustix::process::Pid::from_raw(pid).unwrap();
    assert!(rustix::process::test_kill_process(pid).is_err(), "it lives");
}

#[test]
fn a_socket_that_nobody_answers_does_not_count() {
    need_sockets!();
    let rig = Rig::new("listens");
    rig.allow();
    drop(UnixListener::bind(rig.data().join("daemon.sock")).unwrap());
    assert!(rig.data().join("daemon.sock").exists());
    assert_eq!(rig.state().0, ServiceState::Started);
}

#[test]
fn stopping_keeps_what_the_service_wrote() {
    need_sockets!();
    let rig = Rig::new("stuck");
    rig.allow();
    rig.state();
    let log = rig.services.log_file(PLUGIN);
    fs::write(&log, "agent 7 failed\n").unwrap();
    rig.remove();
    let log = fs::read_to_string(log).unwrap();
    assert!(log.starts_with("agent 7 failed\n"), "{log}");
}

/// Many windows can fill the queue of a busy service: it still runs, and
/// Ruvi must not hang on it.
#[test]
fn a_busy_service_counts_as_running() {
    need_sockets!();
    let rig = Rig::new("listens");
    let _busy = {
        use rustix::net::{AddressFamily, SocketAddrUnix, SocketType, bind, listen, socket};
        let address = SocketAddrUnix::new(rig.data().join("daemon.sock")).unwrap();
        let socket = socket(AddressFamily::UNIX, SocketType::STREAM, None).unwrap();
        bind(&socket, &address).unwrap();
        listen(&socket, 1).unwrap();
        socket
    };
    // More than the queue takes, and nobody takes them from it.
    for _ in 0..10 {
        assert_eq!(rig.state().0, ServiceState::Running);
    }
}

#[test]
fn an_update_is_pending_until_the_new_version_runs() {
    need_sockets!();
    let rig = Rig::new("listens");
    rig.allow();
    rig.state();
    rig.install("listens", URL, &REV.replace('0', "a"));
    assert_eq!(rig.state(), (ServiceState::Running, true));
    // The service ends by itself, which is normal, and starts again.
    fs::write(rig.data().join("quit"), "").unwrap();
    let socket = rig.data().join("daemon.sock");
    while socket::answers(&socket).unwrap() {
        std::thread::sleep(TICK);
    }
    fs::remove_file(rig.data().join("quit")).unwrap();
    assert_eq!(rig.state(), (ServiceState::Started, false));
}

#[test]
fn removing_stops_the_service_and_forgets_the_yes() {
    need_sockets!();
    let rig = Rig::new("listens");
    rig.allow();
    rig.state();
    assert_eq!(rig.remove(), Outcome::Removed);
    assert_eq!(rig.runs(), ["serve", "stop"]);
    assert!(!rig.is_installed());
    assert!(!rig.services.is_allowed(PLUGIN, URL));
    assert!(rig.data().is_dir(), "the plugin's data stays");
}

#[test]
fn a_stop_that_fails_keeps_everything() {
    need_sockets!();
    let rig = Rig::new("stuck");
    rig.allow();
    rig.state();
    let Outcome::Failed(error) = rig.remove() else {
        panic!("it must fail");
    };
    let message = error.to_string();
    assert!(message.contains("two agents are busy"), "{message}");
    assert!(rig.is_installed());
    assert!(rig.services.is_allowed(PLUGIN, URL));
}

#[test]
fn removing_runs_nothing_the_user_never_allowed() {
    need_sockets!();
    let rig = Rig::new("listens");
    let _by_hand = UnixListener::bind(rig.data().join("daemon.sock")).unwrap();
    assert_eq!(rig.remove(), Outcome::Removed);
    assert_eq!(rig.runs(), [""; 0]);
}

#[test]
fn a_service_that_does_not_run_is_not_stopped() {
    let rig = Rig::new("stuck");
    rig.allow();
    assert_eq!(rig.remove(), Outcome::Removed);
    assert_eq!(rig.runs(), [""; 0]);
}
