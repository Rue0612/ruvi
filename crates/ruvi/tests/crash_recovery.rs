#![forbid(unsafe_code)]
#![cfg(unix)]
//! Unsaved changes survive a killed Ruvi (decision 0043), on a real terminal.

#[path = "../../test-support/needs.rs"]
mod needs;

use needs::Need;
use std::fs;
use std::process::Command;

use tempfile::tempdir;

const RUVI_BIN: &str = env!("CARGO_BIN_EXE_ruvi");

/// Kills Ruvi with unsaved changes once their copy is on disk, opens the file
/// again and recovers them. Prints what the second Ruvi left behind.
const SCRIPT: &str = r#"
import fcntl, glob, os, pty, select, signal, struct, subprocess, sys, termios, time

ruvi, path, copies = sys.argv[1:]
LIMIT = 20.0

def start():
    master, slave = pty.openpty()
    fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 24, 90, 0, 0))
    def own_terminal():
        os.setsid()
        fcntl.ioctl(slave, termios.TIOCSCTTY, 0)
    proc = subprocess.Popen([ruvi, path], stdin=slave, stdout=slave, stderr=slave,
                            preexec_fn=own_terminal)
    os.close(slave)
    return proc, master

def wait_until(master, done, what):
    seen = b""
    end = time.monotonic() + LIMIT
    while not done(seen):
        if time.monotonic() > end:
            raise TimeoutError(f"no {what}: {seen!r}")
        if select.select([master], [], [], 0.05)[0]:
            try:
                seen += os.read(master, 65536)
            except OSError:
                pass

proc, master = start()
wait_until(master, lambda seen: b"NORMAL" in seen, "first screen")
os.write(master, b"A_lost\x1b")
wait_until(master, lambda _: glob.glob(copies), "recovery copy")
proc.send_signal(signal.SIGKILL)
proc.wait()
print("on disk:", open(path).read().strip())

proc, master = start()
wait_until(master, lambda seen: b"unsaved" in seen, "question")
os.write(master, b"r")
wait_until(master, lambda seen: b"recovered" in seen, "answer")
os.write(master, b":wq\r")
wait_until(master, lambda _: proc.poll() is not None, "exit")
print("recovered:", open(path).read().strip())
print("copies left:", len(glob.glob(copies)))
"#;

#[test]
fn a_killed_ruvi_offers_the_unsaved_changes_back() {
    if !needs::available(&[Need::Terminal]) {
        return;
    }
    let dir = tempdir().unwrap();
    let config = dir.path().join("config/ruvi");
    fs::create_dir_all(&config).unwrap();
    fs::write(
        config.join("config.toml"),
        // The script answers the moment the question shows.
        "question_delay = 0\n[statusline]\nstyle = \"classic\"\n",
    )
    .unwrap();
    let file = dir.path().join("notes.txt");
    fs::write(&file, "line\n").unwrap();

    let output = Command::new("python3")
        .arg("-c")
        .arg(SCRIPT)
        .arg(RUVI_BIN)
        .arg(&file)
        .arg(dir.path().join("data/ruvi/recovery/*.swp"))
        .env("XDG_CONFIG_HOME", dir.path().join("config"))
        .env("XDG_DATA_HOME", dir.path().join("data"))
        .env("XDG_STATE_HOME", dir.path().join("state"))
        .output()
        .expect("run python3");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "on disk: line\nrecovered: line_lost\ncopies left: 0\n"
    );
}
