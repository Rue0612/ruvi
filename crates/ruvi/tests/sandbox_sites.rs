//! What a plugin reaches on the internet (decision 0057): the real plugin
//! host starts a Python plugin in bubblewrap, and it tries the ways out.
//!
//! No test needs the internet. An allowed site here has no address, so the
//! filter answers 502 for it and 403 for any other.
#![cfg(target_os = "linux")]

#[expect(
    clippy::allow_attributes,
    reason = "some sandbox test binaries use every helper so #[expect(dead_code)] is unfulfilled there"
)]
#[allow(
    dead_code,
    reason = "each sandbox test binary uses part of the helpers"
)]
mod sandbox_support;

#[path = "../../test-support/needs.rs"]
mod needs;

use needs::Need;
use std::net::{TcpListener, UdpSocket};
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ruvi_core::plugin_api::Capability;
use ruvi_core::sandbox::SandboxLauncher;
use ruvi_protocols::plugin::CommandRunParams;
use ruvi_protocols::plugin_host::{HostEvent, HostOptions, Launch, PluginDef, PluginHost};
use ruvi_protocols::site_filter::LiveSites;
use sandbox_support::{World, layered};

/// A site the user allows. `.invalid` never has an address (RFC 2606).
const ALLOWED_SITE: &str = "allowed.invalid";
/// The error code the plugin answers with, as Ruvi shows it.
const PLUGIN_ERROR: &str = "-32000: ";
const ANSWER_TIMEOUT: Duration = Duration::from_secs(20);
const POLL_INTERVAL: Duration = Duration::from_millis(10);
/// How long the host waits for a datagram that should never come.
const UDP_WAIT: Duration = Duration::from_millis(500);

/// Runs the lines of its command as Python and answers what they printed.
const PLUGIN: &str = r#"
import contextlib, io, json, os, socket, sys, urllib.parse
def ask(target, proxy=None):
    proxy = proxy or urllib.parse.urlsplit(os.environ["HTTPS_PROXY"]).netloc
    host, port = proxy.split(":")
    with socket.create_connection((host, int(port)), 10) as s:
        s.sendall(f"CONNECT {target} HTTP/1.1\r\n\r\n".encode())
        return s.makefile("rb").readline().split()[1].decode()
def attempt(action):
    try:
        return action() or "ok"
    except OSError as e:
        return "refused"
def answer(message):
    raw = json.dumps({"jsonrpc": "2.0", **message}).encode()
    sys.stdout.buffer.write(b"Content-Length: %d\r\n\r\n" % len(raw) + raw)
    sys.stdout.buffer.flush()
while True:
    size = 0
    while (line := sys.stdin.buffer.readline().strip()):
        size = int(line.split(b":")[1])
    if not size:
        break
    asked = json.loads(sys.stdin.buffer.read(size))
    if asked["method"] == "initialize":
        answer({"id": asked["id"], "result": {"protocolVersion": 1}})
    elif asked["method"] == "command/run":
        printed = io.StringIO()
        with contextlib.redirect_stdout(printed):
            exec(asked["params"]["args"])
        answer({"id": asked["id"], "error": {"code": -32000, "message": printed.getvalue()}})
    elif asked["method"] == "shutdown":
        answer({"id": asked["id"], "result": None})
"#;

/// The bubblewrap launcher, or `None` (skip) without it or Python, which the
/// CI has.
fn launcher() -> Option<SandboxLauncher> {
    let python = Command::new("python3").arg("--version").output().is_ok();
    assert!(python || !needs::require_all(), "Python must work in CI");
    layered().filter(|_| python)
}

/// Starts the plugin with [`ALLOWED_SITE`] when `with_site`, and returns what
/// `script` printed inside the sandbox, or why the plugin did not start.
fn run(launcher: SandboxLauncher, with_site: bool, script: &str) -> String {
    run_and_tell(launcher, with_site, script).0
}

/// The same, and what the user was told meanwhile.
fn run_and_tell(launcher: SandboxLauncher, with_site: bool, script: &str) -> (String, Vec<String>) {
    let world = World::new();
    let source: PathBuf = world.outside.join("source");
    std::fs::create_dir(&source).unwrap();
    std::fs::write(source.join("plugin.py"), PLUGIN).unwrap();
    let mut host = PluginHost::new(HostOptions::default(), Arc::new(|| {}));
    host.register(PluginDef {
        launch: Launch {
            name: "demo".to_owned(),
            command: vec!["python3".to_owned(), "plugin.py".to_owned()],
            cwd: source,
            data_dir: world.data.clone(),
            // Everything a plugin can be allowed, to show that none of it
            // opens the network.
            granted: Capability::ALL.to_vec(),
            sites: with_site.then(|| LiveSites::new([ALLOWED_SITE.parse().unwrap()].into(), None)),
            sandbox: Some(launcher),
            ..Launch::default()
        },
        activation_events: std::collections::BTreeSet::default(),
        missing: Vec::new(),
    });
    host.run_command(
        "demo",
        CommandRunParams {
            name: "Demo".to_owned(),
            args: script.to_owned(),
            range: None,
        },
    );
    let deadline = Instant::now() + ANSWER_TIMEOUT;
    let (mut answer, mut told) = (None, Vec::new());
    while answer.is_none() && Instant::now() < deadline {
        answer = host.poll().into_iter().find_map(|event| match event {
            HostEvent::CommandFinished { result, .. } => result.err(),
            HostEvent::Notice { message, .. } => {
                told.push(message);
                None
            }
            _ => None,
        });
        std::thread::sleep(POLL_INTERVAL);
    }
    host.shutdown();
    let answer = answer.expect("the plugin answered");
    // Ruvi names the plugin and the command before what it answered.
    let printed = answer.split_once(PLUGIN_ERROR).map(|(_, text)| text);
    (printed.unwrap_or(&answer).to_owned(), told)
}

/// Also from a program the plugin starts, which inherits the proxy.
#[test]
fn only_a_listed_site_gets_through_the_filter() {
    if !needs::available(&[Need::UnixSocket, Need::NestedSandbox]) {
        return;
    }
    let Some(launcher) = launcher() else { return };
    let script = format!(
        "import subprocess\n\
         print(ask('{ALLOWED_SITE}:443'), ask('other.invalid:443'), ask('{ALLOWED_SITE}:22'))\n\
         child = 'import os; print(os.environ[\"https_proxy\"] == os.environ[\"HTTPS_PROXY\"])'\n\
         print(subprocess.run([sys.executable, '-c', child], capture_output=True, text=True).stdout)"
    );
    let (printed, told) = run_and_tell(launcher, true, &script);
    let words: Vec<&str> = printed.split_whitespace().collect();
    assert_eq!(words, ["502", "403", "403", "True"], "{printed}");
    let blocked = |what: &str| format!("Plugin demo tried to reach {what}. Ruvi blocked it");
    let told: Vec<_> = told.iter().filter(|m| m.contains("tried")).collect();
    let port = format!("port 22 of {ALLOWED_SITE}");
    assert_eq!(told, [&blocked("other.invalid"), &blocked(&port)]);
}

/// Why: a program that ignores the proxy must find no other way out.
#[test]
fn nothing_goes_around_the_filter() {
    if !needs::available(&[Need::LocalTcp, Need::UnixSocket, Need::NestedSandbox]) {
        return;
    }
    let Some(launcher) = launcher() else { return };
    let tcp = TcpListener::bind("127.0.0.1:0").unwrap();
    let udp = UdpSocket::bind("127.0.0.1:0").unwrap();
    udp.set_read_timeout(Some(UDP_WAIT)).unwrap();
    let script = format!(
        "tcp = lambda a: attempt(lambda: socket.create_connection(a, 5).close())\n\
         print(tcp(('127.0.0.1', {})), tcp(('1.1.1.1', 443)))\n\
         u = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)\n\
         attempt(lambda: u.sendto(b'x', ('127.0.0.1', {})))\n\
         print(attempt(lambda: u.sendto(b'x', ('1.1.1.1', 53)) and None))\n\
         print(attempt(lambda: socket.getaddrinfo('example.com', 443) and None))",
        tcp.local_addr().unwrap().port(),
        udp.local_addr().unwrap().port(),
    );
    for with_site in [false, true] {
        let printed = run(launcher.clone(), with_site, &script);
        let words: Vec<&str> = printed.split_whitespace().collect();
        assert_eq!(words, ["refused"; 4], "sites: {with_site}: {printed}");
        assert!(udp.recv_from(&mut [0]).is_err(), "a datagram left");
    }
    // Both ports are open to a program outside the sandbox.
    std::net::TcpStream::connect(tcp.local_addr().unwrap()).unwrap();
    let outside = UdpSocket::bind("127.0.0.1:0").unwrap();
    outside.send_to(b"x", udp.local_addr().unwrap()).unwrap();
    udp.recv_from(&mut [0]).unwrap();
}

#[test]
fn without_sites_there_is_no_proxy() {
    if !needs::available(&[Need::NestedSandbox]) {
        return;
    }
    let Some(launcher) = launcher() else { return };
    let printed = run(launcher, false, "print(os.environ.get('HTTPS_PROXY'))");
    assert_eq!(printed.trim(), "None");
}

/// Why: Landlock alone leaves UDP open, so the list would be a promise.
#[test]
fn a_plugin_with_sites_does_not_start_without_bubblewrap() {
    let landlock_alone = SandboxLauncher {
        trampoline: PathBuf::from(env!("CARGO_BIN_EXE_ruvi")),
        ..SandboxLauncher::default()
    };
    let refused = run(landlock_alone, true, "print('ran')");
    assert!(refused.contains("bubblewrap"), "{refused}");
    assert!(!refused.contains("ran\n"), "{refused}");
}
