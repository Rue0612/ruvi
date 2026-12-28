//! What the editor asks the process, each on a connection of its own.

use std::fs::File;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use ruvi_core::sandbox::{ProjectRoot, ServiceFolders};
use ruvi_protocols::plugin::ServiceStartResult;

use super::Env;
use super::place::Place;
use super::request::{Reply, Request, StartParams, receive, send};
use super::window::{POLL_EVERY, ServicesProcess, Try};

/// The most a request takes. Longer than all the limits of the process
/// together: 105 s for an old service that ends, and 10 s each to find the new
/// one, prepare it and wait until it is ready.
const REPLY_LIMIT: Duration = Duration::from_secs(150);
/// Said when it went away before it answered.
const GONE: &str = "it ended before it answered";

/// Keeps the services of a plugin off, until it is dropped.
#[derive(Debug)]
pub struct Held {
    _by: By,
}

#[derive(Debug)]
#[expect(dead_code, reason = "only closing them says something")]
enum By {
    /// The process, while this connection is open.
    Process(UnixStream),
    /// Its lock: it doesn't run, and can't start.
    Nobody(File),
}

impl ServicesProcess {
    /// Makes sure that the service of `plugin` runs for the folder `opened`,
    /// with `env`. The process must run ([`Self::start`]). It decides by
    /// itself what the service may do, from the user's files.
    ///
    /// # Errors
    /// Why it doesn't run, for the user.
    pub fn run(
        &self,
        plugin: &str,
        opened: &ProjectRoot,
        env: Env,
    ) -> Result<ServiceStartResult, String> {
        let place = Place::find(&self.paths, self.runtime.clone())?;
        let request = Request::Start(StartParams::new(plugin, opened, env));
        let end = Instant::now() + self.limit;
        loop {
            match self.try_connect(&place, false, end)? {
                Try::Connected(connection) => {
                    return match ask(&connection.stream, &request)? {
                        Reply::Runs(result) => Ok(result),
                        Reply::Refused(reason) => Err(reason),
                        Reply::Held => Err(GONE.to_owned()),
                    };
                }
                Try::Nobody => return Err(GONE.to_owned()),
                Try::Ending if Instant::now() >= end => return Err(GONE.to_owned()),
                Try::Ending => std::thread::sleep(POLL_EVERY),
            }
        }
    }

    /// Ends the services of `plugin` in every project, and keeps any from
    /// starting until the returned value is dropped.
    ///
    /// # Errors
    /// Why one may still run, for the user.
    pub fn hold(&self, plugin: &str) -> Result<Held, String> {
        let place = Place::find(&self.paths, self.runtime.clone())?;
        let end = Instant::now() + self.limit;
        loop {
            if let Some(lock) = place.lock()? {
                return Ok(Held {
                    _by: By::Nobody(lock),
                });
            }
            match self.try_connect(&place, false, end)? {
                Try::Connected(connection) => {
                    let request = Request::Hold {
                        plugin: plugin.to_owned(),
                    };
                    return match ask(&connection.stream, &request)? {
                        Reply::Held => Ok(Held {
                            _by: By::Process(connection.stream),
                        }),
                        Reply::Refused(reason) => Err(reason),
                        Reply::Runs(_) => Err(GONE.to_owned()),
                    };
                }
                Try::Nobody | Try::Ending if Instant::now() >= end => {
                    return Err(super::window::OUT_OF_REACH.to_owned());
                }
                Try::Nobody | Try::Ending => std::thread::sleep(POLL_EVERY),
            }
        }
    }

    /// Where the service of `plugin` takes the windows of the folder `opened`.
    /// `None` when there can't be a socket: `service/start` says why.
    #[must_use]
    pub fn client_socket(&self, plugin: &str, opened: &ProjectRoot) -> Option<PathBuf> {
        let place = Place::find(&self.paths, self.runtime.clone());
        let home = PathBuf::from(std::env::var_os("HOME")?);
        let folders = ServiceFolders::of(&self.paths.plugin_data_dir(plugin), opened, &home);
        let sockets = place.and_then(|place| {
            let sockets = folders.sockets(&place.services, plugin);
            sockets.map_err(|err| err.to_string())
        });
        match sockets {
            Ok(sockets) => Some(sockets.client),
            Err(err) => {
                tracing::warn!(target: "ruvi::plugin", "{plugin}: its service: {err}");
                None
            }
        }
    }
}

fn ask(stream: &UnixStream, request: &Request) -> Result<Reply, String> {
    let fail = |err: std::io::Error| {
        tracing::warn!(target: "ruvi::plugin", "services: {err}");
        GONE.to_owned()
    };
    stream.set_read_timeout(Some(REPLY_LIMIT)).map_err(fail)?;
    send(stream, request).map_err(fail)?;
    receive(stream).map_err(fail)
}
