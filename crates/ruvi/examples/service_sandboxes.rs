//! Ruvi's side of a service's sandboxes (decision 0068) and of its sign-in
//! port (0073) on its own, for the tests of a plugin whose service asks for
//! them. An example is never part of a release.
//!
//! ```sh
//! cargo run -p ruvi --example service_sandboxes -- \
//!     --read DIR --write DIR --execute DIR --listen-local DIR -- RUVI SOCKET
//! ```
//!
//! The options are what the service has, as for `ruvi --sandbox-exec`. `RUVI`
//! is the `ruvi` program of the same build. It listens at `SOCKET`, in a folder
//! that no sandbox gets, prints `ready`, and answers until it is ended. A port
//! opens as for a service with a site and `open-links`.

#[cfg(target_os = "linux")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    linux::serve()
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("a service's sandboxes need Linux");
    std::process::exit(1);
}

#[cfg(target_os = "linux")]
mod linux {
    use std::collections::BTreeSet;
    use std::error::Error;
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::thread;

    use ruvi_core::sandbox::{
        BUBBLEWRAP_PROGRAM, SandboxPolicy, ServiceBubblewrap, ServiceGrants, Trampoline,
        find_program, sign_of_life,
    };
    use ruvi_core::site::Site;
    use ruvi_plugin_sdk::services::{Lines, ServiceRequest, Wait};
    use ruvi_protocols::service_sandbox::SandboxBroker;
    use ruvi_protocols::sign_in_port::SignInPorts;
    use ruvi_protocols::site_filter::LiveSites;

    /// A port is only for a service with a site. Nothing here reaches it.
    const SITE: &str = "login.example.com";

    pub fn serve() -> Result<(), Box<dyn Error>> {
        let asked = SandboxPolicy::parse_args(std::env::args_os().skip(1))?;
        let [socket] = asked.args.as_slice() else {
            return Err("expected `-- RUVI SOCKET` at the end".into());
        };
        let socket = PathBuf::from(socket);
        let folder = socket.parent().ok_or("SOCKET needs a folder")?;
        let path_var = std::env::var_os("PATH");
        let bubblewrap = find_program(BUBBLEWRAP_PROGRAM, Path::new("/"), path_var.as_deref())
            .ok_or("bubblewrap isn't installed")?;
        let program = Path::new(&asked.program);
        // Until the end: the sandboxes start nothing without it.
        let _lives = sign_of_life(program)?;
        let broker = SandboxBroker::new(
            ServiceBubblewrap::check(&bubblewrap)?,
            Trampoline::open(program)?,
            ServiceGrants::new(&asked.policy, &[folder.to_path_buf()])?,
        )?;
        let sites = LiveSites::new(BTreeSet::from([SITE.parse::<Site>()?]), None);
        let sign_ins = Arc::new(SignInPorts::new(true, sites)?);
        let listener = UnixListener::bind(&socket)?;
        println!("ready");
        for connection in listener.incoming() {
            let connection = connection?;
            let (broker, sign_ins) = (Arc::clone(&broker), Arc::clone(&sign_ins));
            thread::spawn(move || {
                if let Err(error) = answer(&broker, &sign_ins, connection) {
                    eprintln!("a connection failed: {error}");
                }
            });
        }
        Ok(())
    }

    fn answer(
        broker: &SandboxBroker,
        sign_ins: &SignInPorts,
        connection: UnixStream,
    ) -> Result<(), Box<dyn Error>> {
        let mut lines = Lines::new(connection);
        let Some(line) = lines.next(Wait::Forever)? else {
            return Ok(());
        };
        match serde_json::from_slice(&line.text)? {
            ServiceRequest::Run(request) => broker.serve(&lines, request, line.descriptors)?,
            ServiceRequest::TakeConnections => return Err("it has no windows to give".into()),
            ServiceRequest::SignIn(asked) => sign_ins.serve(&lines, &asked)?,
            ServiceRequest::Work {} => {}
        }
        Ok(())
    }
}
