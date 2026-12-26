//! The plugin's end of the site filter (decision 0057): a loopback port that
//! HTTPS clients take as their proxy, joined to the filter's Unix socket.
//!
//! The plugin has a network namespace of its own, so only it sees the port.
//! The bridge is a process apart, because the trampoline becomes the plugin,
//! and runs under tighter rules than it.

use std::io;
use std::net::{Ipv4Addr, Shutdown, TcpListener, TcpStream};
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;

use ruvi_core::sandbox::{SITE_BRIDGE_FLAG, SandboxPolicy};

use super::backend;

/// Variables HTTPS clients read the proxy from, and those that would send
/// some sites around it.
const PROXY_VARS: [&str; 2] = ["HTTPS_PROXY", "https_proxy"];
const BYPASS_VARS: [&str; 2] = ["NO_PROXY", "no_proxy"];

/// Starts the bridge to `socket` and returns its port. The port is open
/// before the plugin starts, so its first request waits instead of failing.
pub fn start(socket: &Path) -> io::Result<u16> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let port = listener.local_addr()?.port();
    Command::new(std::env::current_exe()?)
        .arg(SITE_BRIDGE_FLAG)
        .arg(socket)
        .env_clear()
        .stdin(OwnedFd::from(listener))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    Ok(port)
}

/// Tells `program` to use the bridge on `port`.
pub fn set_proxy(program: &mut Command, port: u16) {
    let proxy = format!("http://{}:{port}", Ipv4Addr::LOCALHOST);
    for name in PROXY_VARS {
        program.env(name, &proxy);
    }
    for name in BYPASS_VARS {
        program.env_remove(name);
    }
}

/// `ruvi --site-bridge <socket>`: joins every connection to the port on its
/// standard input to the filter's socket. Returns only on failure.
pub fn run(socket: &Path) -> Result<(), String> {
    let explain = |e: io::Error| format!("site bridge: {e}");
    let input = io::stdin().as_fd().try_clone_to_owned().map_err(explain)?;
    let listener = TcpListener::from(input);
    // No file, program or new connection of its own: taking it over gives a
    // plugin nothing.
    backend::apply(&SandboxPolicy::default(), None)?;
    for client in listener.incoming() {
        let client = client.map_err(explain)?;
        let socket = socket.to_path_buf();
        // With no thread to serve it, the connection closes.
        let _ = thread::Builder::new().spawn(move || {
            if let Ok(filter) = UnixStream::connect(socket) {
                join(&client, &filter);
            }
        });
    }
    Ok(())
}

/// Copies both ways until both sides are done sending.
fn join(client: &TcpStream, filter: &UnixStream) {
    thread::scope(|scope| {
        scope.spawn(|| {
            let _ = io::copy(&mut &*client, &mut &*filter);
            let _ = filter.shutdown(Shutdown::Write);
        });
        let _ = io::copy(&mut &*filter, &mut &*client);
        let _ = client.shutdown(Shutdown::Write);
    });
}
