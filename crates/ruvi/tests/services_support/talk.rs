//! A window's connection to the service, made by a stand-in for its plugin.

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::os::fd::{AsFd as _, OwnedFd};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::Instant;

use ruvi_core::sandbox::BUBBLEWRAP_PROGRAM;
use ruvi_plugin_sdk::services::{Lines, ServiceEvent, Wait, send_line};

use super::WAIT_LIMIT;

/// Before the socket that a plugin connects to ([`connect_as_plugin`]).
const PLUGIN_MARK: &str = "connects=";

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

    /// What the service says about `what`: see `obey`.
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

/// Makes this process a plugin when its arguments say so.
pub fn connect_if_plugin() {
    let mut args = std::env::args();
    if let Some(socket) = args.find_map(|arg| arg.strip_prefix(PLUGIN_MARK).map(str::to_owned)) {
        connect_as_plugin(&socket);
    }
}
