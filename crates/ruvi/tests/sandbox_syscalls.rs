//! The system calls a plugin is refused (`ruvi --sandbox-exec`), with and
//! without bubblewrap. A Python program inside the sandbox makes each call and
//! reports the error.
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
use std::path::Path;
use std::process::Command;

use ruvi_core::plugin_api::Capability;
use ruvi_core::sandbox::{OwnFiles, PluginSandbox, SandboxLauncher, find_program};
use sandbox_support::{World, launchers};

/// `libc` does not name it yet.
const OPEN_TREE_ATTR: libc::c_long = 467;
const PYTHON: &str = "python3";
/// `call(name, number, args...)` prints the error of a raw system call.
/// Arguments are harmless ones that an open system call answers with success
/// or with another error.
const PRELUDE: &str = r#"
import ctypes, errno, socket, subprocess, threading
libc = ctypes.CDLL(None, use_errno=True)
def name(e): return errno.errorcode.get(e, str(e)) if e else "ok"
def call(label, number, *args):
    ctypes.set_errno(0)
    done = libc.syscall(ctypes.c_long(number), *[ctypes.c_long(a) for a in args])
    print(label, name(ctypes.get_errno()) if done == -1 else "ok")
def attempt(label, action):
    try:
        action()
        print(label, "ok")
    except OSError as e:
        print(label, name(e.errno))
"#;

/// Linux CI must have Python; elsewhere the tests are skipped without it.
fn can_run() -> bool {
    let ready = Command::new(PYTHON)
        .args(["-c", "import ctypes"])
        .output()
        .is_ok_and(|output| output.status.success());
    assert!(ready || !needs::require_all(), "Python must work in CI");
    ready
}

/// The lines `script` prints as a plugin that may run programs.
fn run_with(launcher: &SandboxLauncher, script: &str) -> Vec<String> {
    let world = World::new();
    let path_var = std::env::var_os("PATH");
    let python = find_program(PYTHON, Path::new("/"), path_var.as_deref())
        .and_then(|found| found.canonicalize().ok())
        .unwrap();
    let policy = PluginSandbox {
        source: &world.data,
        data_dir: &world.data,
        root: None,
        granted: &[Capability::Exec],
        own_files: &OwnFiles::default(),
        program: &python,
        path_var: path_var.as_deref(),
        home: None,
    }
    .policy()
    .unwrap();
    let line = launcher.command_line(&policy, &python);
    let output = Command::new(&line[0])
        .args(&line[1..])
        .args(["-c", &format!("{PRELUDE}{script}")])
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    let lines: Vec<String> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::to_owned)
        .collect();
    assert!(!lines.is_empty(), "{launcher:?}: {stderr}");
    lines
}

/// `call` lines of the script for `(name, number, arguments)`.
fn calls(list: &[(&str, libc::c_long, &str)]) -> String {
    list.iter()
        .map(|(name, number, args)| format!("call('{name}', {number}, {args})"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn expect_all(script: &str, error: &str, count: usize) {
    for launcher in launchers() {
        let lines = run_with(&launcher, script);
        assert_eq!(lines.len(), count, "{lines:?}");
        for line in &lines {
            let expected = line.ends_with(&format!(" {error}"));
            assert!(expected, "{launcher:?}: {lines:#?}");
        }
    }
}

#[test]
fn rarely_used_kernel_features_look_absent() {
    if !needs::available(&[Need::NestedSandbox]) {
        return;
    }
    if !can_run() {
        return;
    }
    let list = [
        ("io_uring_setup", libc::SYS_io_uring_setup, "1, 0"),
        ("io_uring_enter", libc::SYS_io_uring_enter, "-1, 0, 0, 0, 0"),
        (
            "io_uring_register",
            libc::SYS_io_uring_register,
            "-1, 0, 0, 0",
        ),
        ("keyctl", libc::SYS_keyctl, "0, -3, 0"),
        ("add_key", libc::SYS_add_key, "0, 0, 0, 0, 0"),
        ("request_key", libc::SYS_request_key, "0, 0, 0, 0"),
        (
            "perf_event_open",
            libc::SYS_perf_event_open,
            "0, 0, -1, -1, 0",
        ),
        ("userfaultfd", libc::SYS_userfaultfd, "1"),
        ("bpf", libc::SYS_bpf, "0, 0, 0"),
        ("clone3", libc::SYS_clone3, "0, 0"),
    ];
    expect_all(&calls(&list), "ENOSYS", list.len());
}

#[test]
fn namespaces_and_mounts_are_refused() {
    if !needs::available(&[Need::NestedSandbox]) {
        return;
    }
    if !can_run() {
        return;
    }
    let new_user = libc::CLONE_NEWUSER.to_string();
    let clone_args = format!("{new_user} | {}, 0, 0, 0, 0", libc::SIGCHLD);
    let list = [
        ("unshare", libc::SYS_unshare, new_user.as_str()),
        ("clone", libc::SYS_clone, clone_args.as_str()),
        ("setns", libc::SYS_setns, "-1, 0"),
        ("mount", libc::SYS_mount, "0, 0, 0, 0, 0"),
        ("umount2", libc::SYS_umount2, "0, 0"),
        ("pivot_root", libc::SYS_pivot_root, "0, 0"),
        ("open_tree", libc::SYS_open_tree, "-1, 0, 0"),
        ("move_mount", libc::SYS_move_mount, "-1, 0, -1, 0, 0"),
        ("fsopen", libc::SYS_fsopen, "0, 0"),
        ("fsconfig", libc::SYS_fsconfig, "-1, 0, 0, 0, 0"),
        ("fsmount", libc::SYS_fsmount, "-1, 0, 0"),
        ("fspick", libc::SYS_fspick, "-1, 0, 0"),
        ("mount_setattr", libc::SYS_mount_setattr, "-1, 0, 0, 0, 0"),
        ("open_tree_attr", OPEN_TREE_ATTR, "-1, 0, 0, 0, 0"),
    ];
    expect_all(&calls(&list), "EPERM", list.len());
}

#[test]
fn only_common_socket_families_exist() {
    if !needs::available(&[Need::NestedSandbox]) {
        return;
    }
    if !can_run() {
        return;
    }
    let families = [
        libc::AF_ALG,
        libc::AF_VSOCK,
        libc::AF_RXRPC,
        libc::AF_PACKET,
        libc::AF_KEY,
        libc::AF_BLUETOOTH,
        libc::AF_TIPC,
    ];
    let script = families
        .map(|family| {
            let (call, kind) = (libc::SYS_socket, libc::SOCK_SEQPACKET);
            format!("call('socket {family}', {call}, {family}, {kind}, 0)")
        })
        .join("\n");
    expect_all(&script, "EAFNOSUPPORT", families.len());
}

#[test]
fn kernel_tls_cannot_be_turned_on() {
    if !needs::available(&[Need::NestedSandbox]) {
        return;
    }
    if !can_run() {
        return;
    }
    let script = format!(
        "s = socket.socket()\n\
         attempt('ulp', lambda: s.setsockopt({}, {}, b'tls'))\n",
        libc::IPPROTO_TCP,
        libc::TCP_ULP
    );
    expect_all(&script, "EPERM", 1);
}

/// What ordinary programs need still works.
#[test]
fn ordinary_programs_still_work() {
    if !needs::available(&[Need::NestedSandbox]) {
        return;
    }
    if !can_run() {
        return;
    }
    let script = format!(
        "for family in (socket.AF_UNIX, socket.AF_INET):\n\
         \x20   attempt('socket', lambda: socket.socket(family).close())\n\
         attempt('netlink', lambda: socket.socket(socket.AF_NETLINK, socket.SOCK_RAW).close())\n\
         attempt('pair', lambda: socket.socketpair())\n\
         attempt('nodelay', lambda: socket.socket().setsockopt({}, {}, 1))\n\
         attempt('process', lambda: subprocess.run(['true'], check=True))\n\
         t = threading.Thread(target=lambda: print('thread ok')); t.start(); t.join()\n",
        libc::IPPROTO_TCP,
        libc::TCP_NODELAY
    );
    expect_all(&script, "ok", 7);
}
