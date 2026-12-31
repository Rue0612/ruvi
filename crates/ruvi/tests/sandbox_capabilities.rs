//! End-to-end Linux tests for `listen-local` sandbox enforcement
//! (`ruvi --sandbox-exec` + `bwrap`). The ones of Git data are in
//! `sandbox_git.rs`.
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
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::process::Stdio;

use ruvi_core::plugin_api::Capability;
use sandbox_support::{
    ALLOWED, CLIENT_PING, DENIED, ECHO_PREFIX, LEAVES_FOLDER, LINK_TO, READY_LINE, World, blocked,
    landlock_abi, launchers, layered, path,
};

/// Runs inside the sandbox when the probe variable is set; no-op otherwise.
#[test]
fn probe() {
    sandbox_support::run_probe();
}

/// Creating a Unix socket in `data_dir` fails without `listen-local`, succeeds
/// with `listen-local`, and still fails outside `data_dir` (even in a writable
/// project root).
#[test]
fn listen_local_controls_unix_socket_creation() {
    if !needs::available(&[Need::UnixSocket, Need::NestedSandbox]) {
        return;
    }
    if landlock_abi().is_none() {
        return;
    }
    for l in &launchers() {
        let w = World::new();
        let data_sock = w.data.join("plugin.sock");
        let project_sock = w.project.join("project.sock");
        let outside_sock = w.outside.join("outside.sock");
        assert_eq!(w.probe_path(l, &[], "bind_unix", &data_sock), DENIED);
        assert_eq!(
            w.probe_path(l, &[Capability::ListenLocal], "bind_unix", &data_sock),
            ALLOWED
        );
        let both = [Capability::ListenLocal, Capability::ProjectWrite];
        assert_eq!(w.probe_path(l, &both, "bind_unix", &project_sock), DENIED);
        assert!(blocked(w.probe_path(
            l,
            &[Capability::ListenLocal],
            "bind_unix",
            &outside_sock
        )));
    }
}

/// A plugin that only reads the project can't give one of its files a second
/// name in `data_dir`, where it writes.
#[test]
fn a_project_file_is_not_linked_into_the_data_directory() {
    if !needs::available(&[Need::NestedSandbox]) {
        return;
    }
    if landlock_abi().is_none() {
        return;
    }
    let w = World::new();
    let own = w.data.join("own");
    std::fs::write(&own, "own").unwrap();
    let theirs = w.project.join("file.txt");
    for (at, l) in launchers().iter().enumerate() {
        let link = |from: &Path, name: &str| {
            let to = w.data.join(format!("{name}{at}"));
            let both = format!("hard_link:{}{LINK_TO}{}", path(from), path(&to));
            w.verdict(l, &[Capability::ProjectRead], &both)
        };
        assert_eq!(link(&own, "own"), ALLOWED, "launcher {at}");
        assert_eq!(link(&theirs, "theirs"), LEAVES_FOLDER, "launcher {at}");
    }
}

/// Under bubblewrap, a host client outside the sandbox can connect to a Unix
/// socket created inside `data_dir` with `listen-local`, while host sockets
/// outside `data_dir` remain invisible to the plugin.
#[test]
fn listen_local_allows_host_clients_while_hiding_host_sockets() {
    if !needs::available(&[Need::UnixSocket, Need::NestedSandbox]) {
        return;
    }
    if landlock_abi().is_none() {
        return;
    }
    let Some(l) = layered() else { return };
    let w = World::new();
    let host_sock = w.outside.join("host.sock");
    let _host_listener = UnixListener::bind(&host_sock).expect("bind host socket");
    assert!(blocked(w.probe_path(
        &l,
        &[Capability::ListenLocal],
        "connect_unix",
        &host_sock
    )));

    let sock = w.data.join("mcp.sock");
    let mut child = w
        .command(
            &l,
            &[Capability::ListenLocal],
            &format!("serve_unix:{}", path(&sock)),
        )
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn sandboxed unix server");
    let mut stdout = BufReader::new(child.stdout.take().expect("stdout"));
    let mut ready = false;
    let mut line = String::new();
    while stdout.read_line(&mut line).expect("read stdout") > 0 {
        if line.trim() == READY_LINE {
            ready = true;
            break;
        }
        line.clear();
    }
    if !ready {
        let mut stderr = String::new();
        let _ = child
            .stderr
            .take()
            .expect("stderr")
            .read_to_string(&mut stderr);
        panic!("sandboxed unix server exited before READY: {stderr}");
    }

    let mut client = UnixStream::connect(&sock).expect("host connects to plugin socket");
    client.write_all(CLIENT_PING).expect("write ping");
    let mut reply = Vec::new();
    client.read_to_end(&mut reply).expect("read echo");
    let expected: Vec<u8> = [ECHO_PREFIX, CLIENT_PING].concat();
    assert_eq!(reply, expected);

    let status = child.wait().expect("wait server");
    assert!(status.success(), "server exited with {status}");
}

/// Inside bubblewrap a plugin cannot create user namespaces of its own, not
/// even with `exec`.
#[test]
fn no_user_namespaces_inside_bubblewrap() {
    if !needs::available(&[Need::NestedSandbox]) {
        return;
    }
    let Some(l) = layered().filter(|_| landlock_abi().is_some()) else {
        return;
    };
    let w = World::new();
    assert_eq!(w.verdict(&l, &[Capability::Exec], "noop:"), ALLOWED);
    assert_eq!(w.verdict(&l, &[Capability::Exec], "unshare_user:"), DENIED);
}
