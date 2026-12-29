//! Terminals in the sandboxes that a service asks for (decision 0108), against
//! a real bubblewrap: only when asked for, and never one from outside.
#![cfg(target_os = "linux")]

#[expect(
    clippy::allow_attributes,
    reason = "the sandbox tests share helpers, and #[expect(dead_code)] is unfulfilled in some"
)]
#[allow(dead_code, reason = "each test binary uses part of the helpers")]
mod service_sandbox_support;

#[path = "../../test-support/needs.rs"]
mod needs;

use std::fs::File;
use std::process::Command;

use service_sandbox_support::{Service, shell};

/// Tries to open files, and prints how that went.
const TRY_TO_OPEN: &str = r#"
import errno, os
def attempt(path):
    try:
        os.close(os.open(path, os.O_RDWR | os.O_NOCTTY))
        return "open"
    except OSError as e:
        return errno.errorcode[e.errno]
"#;

/// A service, when this machine can run these tests. CI always can.
fn service() -> Option<Service> {
    let ready = Command::new("python3").arg("--version").output();
    let ready = ready.is_ok_and(|output| output.status.success());
    assert!(ready || !needs::require_all(), "Python must work in CI");
    if ready { Service::new() } else { None }
}

/// What the Python `script` prints in a sandbox.
fn python(service: &Service, terminals: bool, script: &str) -> String {
    let mut request = shell("exec python3 -IS -c \"$0\"");
    let path = "/usr/bin:/bin:/usr/local/bin";
    request.env.insert("PATH".into(), path.into());
    request.args.push(script.to_owned());
    request.terminals = terminals;
    let ended = service.run(request);
    assert_eq!((ended.code, ended.err.as_str()), (0, ""), "{ended:?}");
    ended.out
}

#[test]
fn there_is_no_terminal_unless_asked_for() {
    let Some(service) = service() else {
        return;
    };
    let script = format!("{TRY_TO_OPEN}\nprint(attempt('/dev/ptmx'), attempt('/dev/pts/ptmx'))");
    assert_eq!(python(&service, false, &script), "EACCES EACCES\n");
    assert_eq!(python(&service, true, &script), "open open\n");
}

/// A program in a terminal inside the sandbox: it has a size, it is the
/// program's own terminal, and what is typed arrives.
#[test]
fn a_program_runs_in_a_terminal_of_the_sandbox() {
    let Some(service) = service() else {
        return;
    };
    let script = r#"
import fcntl, os, pty, struct, termios
child, terminal = pty.fork()
if child == 0:
    os.execvp("sh", ["sh", "-c", "read line; echo got $line > /dev/tty; stty size"])
fcntl.ioctl(terminal, termios.TIOCSWINSZ, struct.pack("HHHH", 28, 100, 0, 0))
os.write(terminal, b"keys\n")
said = b""
while True:
    try:
        said += os.read(terminal, 1024)
    except OSError:
        break
os.waitpid(child, 0)
print(said.decode().split())
"#;
    let said = python(&service, true, script);
    assert_eq!(said, "['keys', 'got', 'keys', '28', '100']\n");
}

/// Why: a terminal of the computer would let an agent type in the user's name.
#[test]
fn terminals_from_outside_are_not_there() {
    let Some(service) = service() else {
        return;
    };
    // At least one is open outside meanwhile.
    let new = File::options().read(true).write(true).open("/dev/ptmx");
    let outside = new.unwrap();
    let list = "import os\nprint(sorted(os.listdir('/dev/pts')))";
    assert_eq!(python(&service, true, list), "['ptmx']\n");
    drop(outside);

    // No terminal of its own, and no other device than before.
    let script = format!(
        "{TRY_TO_OPEN}\nprint(*[attempt(p) for p in ('/dev/tty', '/dev/console', '/dev/full')])"
    );
    let tried = python(&service, true, &script);
    let tried: Vec<_> = tried.split_whitespace().collect();
    assert_eq!(tried[0], "ENXIO");
    assert!(["ENOENT", "EACCES"].contains(&tried[1]), "{tried:?}");
    assert_eq!(tried[2], "EACCES");
}

/// Why: this call loads old serial protocols into the kernel, where flaws were
/// found before.
#[test]
fn a_terminal_keeps_its_line_discipline() {
    let Some(service) = service() else {
        return;
    };
    let script = r#"
import errno, fcntl, os, struct, termios
terminal, _ = os.openpty()
try:
    fcntl.ioctl(terminal, termios.TIOCSETD, struct.pack("i", 0))
    print("changed")
except OSError as e:
    print(errno.errorcode[e.errno])
"#;
    assert_eq!(python(&service, true, script), "EPERM\n");
}
