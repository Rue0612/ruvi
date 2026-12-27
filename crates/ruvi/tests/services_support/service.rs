//! A plugin with a service, which is this test binary run again in the real
//! sandbox ([`run_probe`]). It does what a window tells it, so a test tries
//! from inside whatever it wants.

use std::fmt::Write as _;
use std::io::{BufRead as _, BufReader, ErrorKind, Read as _, Write as _, pipe};
use std::net::{Shutdown, TcpStream};
use std::os::fd::{AsFd as _, OwnedFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use ruvi_core::sandbox::{BUBBLEWRAP_PROGRAM, ServiceBubblewrap, find_system_program};
use ruvi_plugin_sdk::services::{
    Files, Lines, SERVICES_ENV, Sandbox, SandboxRequest, ServiceEvent, ServiceRequest,
    SignInListen, SignInPort, Wait, send_line,
};

use super::{User, WAIT_LIMIT, hi, read_line};
use crate::needs::{Need, available};

pub const PLUGIN: &str = "demo";
pub const URL: &str = "https://example.com/demo";
/// What the service may do, unless a test changes it.
const GRANTED: &str = r#""project-read", "exec", "listen-local""#;
/// Before what the service does ([`run_probe`]), among its arguments.
const PROBE_MARK: &str = "does=";
/// Before the socket that a plugin connects to ([`connect_as_plugin`]).
const PLUGIN_MARK: &str = "connects=";

const MANIFEST: &str = r#"
[plugin]
name = "demo"
version = "0.1.0"
protocol = 1

[run]
command = ["bin/demo"]

[permissions]
sites = ["mine.invalid"]

[sidecars]
config = "agents"

[service]
command = ["demod", "probe", "--exact", "--nocapture", "does=DOES"]
request = ["project-read", "exec", "listen-local"]

[service.files.demod]
x86_64-linux = "demod-x86_64-linux"
aarch64-linux = "demod-aarch64-linux"
aarch64-macos = "demod-aarch64-macos"
x86_64-macos = "demod-x86_64-macos"
"#;

impl User {
    /// One who allows the service of [`PLUGIN`], which `does` something
    /// ([`run_probe`]). `None` where no service can run. In CI it always can.
    pub fn with_service(does: &str) -> Option<Self> {
        if !available(&[Need::NestedSandbox]) {
            return None;
        }
        let path_var = std::env::var_os("PATH");
        let found = find_system_program(BUBBLEWRAP_PROGRAM, path_var.as_deref());
        let fit = found.is_some_and(|path| ServiceBubblewrap::check(&path).is_ok());
        if !fit {
            assert!(
                std::env::var_os("GITHUB_ACTIONS").is_none(),
                "no bubblewrap"
            );
            eprintln!("skipped: no bubblewrap fit for a service");
            return None;
        }
        let user = Self::new()?;
        std::fs::create_dir_all(user.project()).unwrap();
        std::fs::write(user.project().join("file"), "project").unwrap();
        std::fs::write(user.home().join("key"), "secret").unwrap();
        user.install(does, 1);
        user.grant(GRANTED);
        Some(user)
    }

    pub fn home(&self) -> PathBuf {
        self.tmp.path().canonicalize().unwrap()
    }

    pub fn project(&self) -> PathBuf {
        self.home().join("code/mine")
    }

    /// Ruvi's own data.
    pub fn data(&self) -> PathBuf {
        self.home().join(".local/share/ruvi")
    }

    /// Installs the plugin, whose service `does` something, at `revision`.
    pub fn install(&self, does: &str, revision: u32) {
        let package = self.data().join("plugins").join(PLUGIN);
        let bin = package.join("source/bin");
        std::fs::create_dir_all(&bin).unwrap();
        let service = bin.join("demod");
        if !service.exists() {
            std::fs::copy(std::env::current_exe().unwrap(), service).unwrap();
        }
        let installed =
            format!("format = 1\nname = \"{PLUGIN}\"\nurl = \"{URL}\"\nrev = \"{revision:040}\"\n");
        std::fs::write(package.join("installed.toml"), installed).unwrap();
        let manifest = MANIFEST.replace("DOES", does);
        std::fs::write(package.join("source/ruvi-plugin.toml"), manifest).unwrap();
    }

    /// Writes a `config.toml` that gives the service `allow`.
    pub fn grant(&self, allow: &str) {
        self.configure(&format!("[plugin.{PLUGIN}.service]\nallow = [{allow}]\n"));
    }

    /// Writes a `config.toml` with the plugin and then `more`.
    pub fn configure(&self, more: &str) {
        let plugin = format!("[plugin.{PLUGIN}]\nurl = \"{URL}\"\nrev = \"{:040}\"\n", 1);
        let config = format!("{plugin}\n{more}");
        std::fs::create_dir_all(self.config()).unwrap();
        std::fs::write(Path::new(&self.config()).join("config.toml"), config).unwrap();
    }

    /// Asks for the service in the project, as a window does. Returns the
    /// answer.
    pub fn ask(&self) -> String {
        self.ask_for(&self.project(), &[])
    }

    pub fn ask_for(&self, project: &Path, more: &[(&str, &str)]) -> String {
        let path = std::env::var("PATH").unwrap();
        let mut env = vec![
            (bytes("PATH"), bytes(&path)),
            (bytes("HOME"), bytes(self.home().to_str().unwrap())),
        ];
        env.extend(more.iter().map(|(name, value)| (bytes(name), bytes(value))));
        let project = bytes(project.to_str().unwrap());
        let request = serde_json::json!({
            "method": "service/start",
            "params": {
                "plugin": PLUGIN, "opened": project, "real": project, "links": [], "byPlugin": false, "wayIsKnown": true, "env": env,
            },
        });
        let stream = self.send(&request.to_string());
        read_line(&stream)
    }

    /// Asks to keep the plugin's services off. They are while the returned
    /// connection is open.
    pub fn hold(&self) -> UnixStream {
        let request = serde_json::json!({
            "method": "service/hold", "params": { "plugin": PLUGIN },
        });
        self.send(&request.to_string())
    }

    /// Says hello, and then `request`.
    pub fn send(&self, request: &str) -> UnixStream {
        let (mut stream, answer) = self.window(&hi());
        assert!(answer.contains(r#""state":"ready""#), "{answer}");
        writeln!(stream, "{request}").unwrap();
        stream
    }

    /// Starts the process and the service.
    pub fn run_service(&mut self) -> usize {
        let process = self.start();
        let answer = self.ask();
        assert!(
            answer.contains(r#""state":"started""#),
            "{answer}{}",
            self.said()
        );
        process
    }

    /// Every socket of services with the file name `name`.
    pub fn sockets(&self, name: &str) -> Vec<PathBuf> {
        let mut found = Vec::new();
        let mut folders = vec![self.runtime().join("ruvi")];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
                if entry.file_type().unwrap().is_dir() {
                    folders.push(entry.path());
                } else if entry.file_name() == name {
                    found.push(entry.path());
                }
            }
        }
        found
    }

    /// Where the service takes the windows.
    pub fn client(&self) -> PathBuf {
        let mut found = self.sockets("client.sock");
        assert_eq!(found.len(), 1, "{found:?}");
        found.remove(0)
    }

    /// A window of the service.
    pub fn talk(&self) -> Talk {
        Talk::to(&self.client())
    }

    /// The logs of the services.
    pub fn said(&self) -> String {
        let state = self.home().join(".local/state/ruvi");
        let mut all = String::new();
        for entry in std::fs::read_dir(state).into_iter().flatten().flatten() {
            let text = std::fs::read_to_string(entry.path()).unwrap_or_default();
            let _ = write!(all, "\n{}:\n{text}", entry.path().display());
        }
        all
    }
}

fn bytes(text: &str) -> Vec<u8> {
    text.as_bytes().to_vec()
}

/// A connection to the service: one line each way, as often as one likes.
pub struct Talk {
    stream: BufReader<UnixStream>,
    plugin: Child,
    /// The plugin ends when it closes.
    _held: Lines,
}

impl Talk {
    /// Ruvi takes only plugins in bubblewrap, so one connects there and hands
    /// the connection over ([`connect_as_plugin`]).
    pub fn to(socket: &Path) -> Self {
        Self::try_to(socket).expect("the plugin connects")
    }

    /// `None` when nobody listens at `socket`.
    pub fn try_to(socket: &Path) -> Option<Self> {
        let (ours, its) = UnixStream::pair().unwrap();
        let plugin = Command::new(BUBBLEWRAP_PROGRAM)
            .args(["--unshare-all", "--die-with-parent", "--bind", "/", "/"])
            .arg(std::env::current_exe().unwrap())
            .args(["probe", "--exact", "--nocapture"])
            .arg(format!("{PLUGIN_MARK}{}", socket.display()))
            .stdin(OwnedFd::from(its))
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let mut held = Lines::new(ours.try_clone().unwrap());
        let end = Instant::now() + WAIT_LIMIT;
        let told = held.next(Wait::Until(end)).unwrap();
        let connected = told.map(|mut line| UnixStream::from(line.descriptors.remove(0)));
        // It is ended also when it could not connect.
        let mut talk = Self {
            stream: BufReader::new(ours),
            plugin,
            _held: held,
        };
        let stream = connected?;
        stream.set_read_timeout(Some(WAIT_LIMIT)).unwrap();
        talk.stream = BufReader::new(stream);
        Some(talk)
    }

    /// What the service says about `what`: see [`obey`].
    pub fn say(&mut self, what: &str) -> String {
        // The answer shows it when nobody hears this.
        let _ = writeln!(self.stream.get_mut(), "{what}");
        self.read()
    }

    /// The next answer. Empty when the service closed the connection.
    pub fn read(&mut self) -> String {
        let mut line = String::new();
        let _ = self.stream.read_line(&mut line);
        line.trim_end().to_owned()
    }
}

impl Drop for Talk {
    fn drop(&mut self) {
        let _ = self.plugin.kill();
        let _ = self.plugin.wait();
    }
}

/// Connects to `socket`, gives the connection to the test at stdin, and stays
/// until the test ends it: Ruvi looks at who connected.
fn connect_as_plugin(socket: &str) -> ! {
    let test = std::io::stdin().as_fd().try_clone_to_owned().unwrap();
    let test = UnixStream::from(test);
    let stream = UnixStream::connect(socket).unwrap();
    send_line(&test, &ServiceEvent::Connection, &[stream.as_fd()]).unwrap();
    drop(stream);
    let _ = (&test).read(&mut [0]);
    std::process::exit(0);
}

/// How many processes of this machine have `mark` in their arguments.
pub fn processes_with(mark: &str) -> usize {
    let entries = std::fs::read_dir("/proc").expect("/proc").flatten();
    let args = entries.filter_map(|entry| std::fs::read(entry.path().join("cmdline")).ok());
    args.filter(|args| String::from_utf8_lossy(args).contains(mark))
        .count()
}

/// Makes this process the service when its arguments say so, for a test named
/// `probe`. What it does:
///
/// - `works`: takes the windows and does what they say ([`obey`]).
/// - `silent`: never asks for the windows.
/// - `dies`: ends at once, with a reason.
/// - `stays`: as `works`, but it doesn't go when Ruvi asks.
/// - `leaves`: as `works`, with a process that outlives it by a bit.
pub fn run_probe() {
    let mut args = std::env::args();
    if let Some(socket) =
        std::env::args().find_map(|arg| arg.strip_prefix(PLUGIN_MARK).map(str::to_owned))
    {
        connect_as_plugin(&socket);
    }
    let Some(does) = args.find_map(|arg| arg.strip_prefix(PROBE_MARK).map(str::to_owned)) else {
        return;
    };
    match does.as_str() {
        "silent" => std::thread::sleep(WAIT_LIMIT * 2),
        "dies" => {
            eprintln!("cannot read its table");
            std::process::exit(3);
        }
        _ => {}
    }
    let mut lines = ask_ruvi(&ServiceRequest::TakeConnections);
    while let Some(line) = lines.next(Wait::Forever).unwrap() {
        for window in line.descriptors {
            let taker = lines.stream().try_clone().unwrap();
            std::thread::spawn(move || {
                let mut window = BufReader::new(UnixStream::from(window));
                let mut said = String::new();
                while window.read_line(&mut said).is_ok_and(|len| len > 0) {
                    let ends = said.trim_end() == "end";
                    let answer = if ends {
                        "ending".to_owned()
                    } else {
                        obey(said.trim_end())
                    };
                    let _ = writeln!(window.get_mut(), "{}", answer.replace('\n', " "));
                    // Stops taking windows, as a service whose work ended does.
                    // Once Ruvi says goodbye too, no answer would arrive.
                    if ends {
                        taker.shutdown(Shutdown::Write).unwrap();
                    }
                    said.clear();
                }
            });
        }
    }
    if does == "stays" {
        std::thread::sleep(WAIT_LIMIT * 2);
    }
    std::process::exit(0);
}

/// A connection to Ruvi that says `request`.
fn ask_ruvi(request: &ServiceRequest) -> Lines {
    let ruvi = std::env::var_os(SERVICES_ENV).expect("a way to Ruvi");
    let stream = UnixStream::connect(ruvi).unwrap();
    send_line(&stream, request, &[]).unwrap();
    Lines::new(stream)
}

/// Does what a window says, and tells how it went.
fn obey(said: &str) -> String {
    let (what, arg) = said.split_once(' ').unwrap_or((said, ""));
    let result = match what {
        "read" => std::fs::read_to_string(arg),
        "write" => std::fs::write(arg, "x").map(|()| "written".to_owned()),
        "remove" => std::fs::remove_file(arg).map(|()| "removed".to_owned()),
        "bind" => UnixListener::bind(arg).map(|_| "bound".to_owned()),
        "connect" => UnixStream::connect(arg).map(|_| "connected".to_owned()),
        "env" => Ok(std::env::vars().map(|(k, v)| format!("{k}={v};")).collect()),
        "run" => Command::new("/bin/sh")
            .args(["-c", arg])
            .output()
            .map(|out| {
                format!(
                    "{:?} {}",
                    out.status.code(),
                    String::from_utf8_lossy(&out.stdout)
                )
            }),
        "sandbox" => sandbox(&own_ruvi(), arg, None),
        // A smaller sandbox that has `arg` too.
        "show" => sandbox(&own_ruvi(), &format!("ls {arg}"), Some(arg)),
        "dial" => TcpStream::connect(arg).map(|_| "connected".to_owned()),
        "site" => ask_proxy(arg),
        "sign-in" => Ok(sign_in(arg)),
        "answer" => {
            let mut port = SIGN_IN.lock().unwrap();
            let end = std::time::Instant::now() + WAIT_LIMIT;
            port.as_mut().unwrap().next(Wait::Until(end))
        }
        "sign-out" => {
            *SIGN_IN.lock().unwrap() = None;
            Ok("closed".to_owned())
        }
        // Asks for the windows once more. Ruvi must hang up.
        "take" => {
            let mut again = ask_ruvi(&ServiceRequest::TakeConnections);
            let end = std::time::Instant::now() + Duration::from_secs(2);
            match again.next(Wait::Until(end)) {
                Ok(None) => Ok("refused".to_owned()),
                other => Ok(format!("{other:?}")),
            }
        }
        // Connections to Ruvi that say nothing.
        "crowd" => {
            let ruvi = std::env::var_os(SERVICES_ENV).expect("a way to Ruvi");
            let crowd = (0..200).map(|_| UnixStream::connect(&ruvi));
            crowd.collect::<Result<Vec<_>, _>>().map(|crowd| {
                std::mem::forget(crowd);
                "crowded".to_owned()
            })
        }
        "crash" => std::process::exit(9),
        "wait" => {
            std::thread::sleep(Duration::from_millis(arg.parse().unwrap()));
            Ok("waited".to_owned())
        }
        _ => Err(ErrorKind::InvalidInput.into()),
    };
    result.unwrap_or_else(|err| format!("failed: {err}"))
}

/// The sign-in port that the service has open.
static SIGN_IN: Mutex<Option<SignInPort>> = Mutex::new(None);

/// Opens a sign-in port, from its number and its path.
fn sign_in(arg: &str) -> String {
    let ruvi = std::env::var_os(SERVICES_ENV).expect("a way to Ruvi");
    let (port, path) = arg.split_once(' ').unwrap();
    let asked = SignInListen {
        port: port.parse().unwrap(),
        path: path.to_owned(),
    };
    match SignInPort::open(Path::new(&ruvi), asked) {
        Ok(port) => {
            *SIGN_IN.lock().unwrap() = Some(port);
            "listening".to_owned()
        }
        Err(err) => err.to_string(),
    }
}

/// The status that the proxy of `HTTPS_PROXY` answers for `target`.
fn ask_proxy(target: &str) -> std::io::Result<String> {
    let Ok(proxy) = std::env::var("HTTPS_PROXY") else {
        return Ok("no proxy".to_owned());
    };
    let mut stream = TcpStream::connect(proxy.trim_start_matches("http://"))?;
    write!(stream, "CONNECT {target} HTTP/1.1\r\n\r\n")?;
    let mut status = String::new();
    BufReader::new(stream).read_line(&mut status)?;
    Ok(status.split(' ').nth(1).unwrap_or_default().to_owned())
}

/// The socket that Ruvi gave this service.
fn own_ruvi() -> PathBuf {
    std::env::var_os(SERVICES_ENV)
        .expect("a way to Ruvi")
        .into()
}

/// Runs the shell command `script` in a smaller sandbox, with `more` to read,
/// which Ruvi makes when asked at the socket `ruvi`.
pub fn sandbox(ruvi: &Path, script: &str, more: Option<&str>) -> std::io::Result<String> {
    let system: Vec<PathBuf> = ["/usr", "/bin", "/lib", "/lib64"].map(PathBuf::from).into();
    let request = SandboxRequest {
        program: "/bin/sh".to_owned(),
        args: vec!["-c".to_owned(), script.to_owned()],
        env: [("PATH".to_owned(), "/usr/bin:/bin".to_owned())].into(),
        working_dir: "/".into(),
        read: system.iter().cloned().chain(more.map(Into::into)).collect(),
        loopback: true,
        execute: system,
        write: vec!["/dev/null".into()],
        ..SandboxRequest::default()
    };
    let (mut out, stdout) = pipe()?;
    let files = Files {
        stdout: Some(stdout.try_clone()?.into()),
        stderr: Some(stdout.into()),
        ..Files::default()
    };
    let started = Sandbox::start(ruvi, request, &files);
    drop(files);
    let mut sandbox = match started {
        Ok(sandbox) => sandbox,
        Err(err) => return Ok(format!("not started: {err}")),
    };
    let mut text = String::new();
    out.read_to_string(&mut text)?;
    Ok(format!("{} {text}", sandbox.wait()?))
}
