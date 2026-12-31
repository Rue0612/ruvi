//! End-to-end tests of the sandboxes that a plugin's service asks for
//! (decision 0068), from the SDK's client to the program inside: they run,
//! end, and leave nothing behind.
#![cfg(target_os = "linux")]

#[expect(
    clippy::allow_attributes,
    reason = "the sandbox tests share helpers, and #[expect(dead_code)] is unfulfilled in some"
)]
#[allow(dead_code, reason = "each test binary uses part of the helpers")]
mod service_sandbox_support;

#[path = "../../test-support/needs.rs"]
mod needs;

use std::io::{Read, Write, pipe};
use std::os::fd::AsFd;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use ruvi_plugin_sdk::services::{Files, Limits, Mount, Sandbox, SandboxRequest, send_line};
use ruvi_protocols::service_sandbox::MAX_SANDBOXES;
use service_sandbox_support::{Service, open, shell};

/// How long a test waits for something that must happen.
const PATIENCE: Duration = Duration::from_secs(20);
const POLL_INTERVAL: Duration = Duration::from_millis(5);

/// How many processes of this machine have `mark` in their arguments.
fn processes_with(mark: &str) -> usize {
    let entries = std::fs::read_dir("/proc").expect("/proc").flatten();
    let args = entries.filter_map(|entry| std::fs::read(entry.path().join("cmdline")).ok());
    args.filter(|args| String::from_utf8_lossy(args).contains(mark))
        .count()
}

/// The bubblewrap outside a sandbox with `mark` in its arguments.
fn bubblewrap_with(mark: &str) -> u32 {
    let entries = std::fs::read_dir("/proc").expect("/proc").flatten();
    let pids = entries.filter_map(|entry| entry.file_name().to_str()?.parse::<u32>().ok());
    let marked = pids.filter(|pid| {
        let read = |name| std::fs::read(format!("/proc/{pid}/{name}")).unwrap_or_default();
        String::from_utf8_lossy(&read("cmdline")).contains(mark) && read("comm") == b"bwrap\n"
    });
    marked.min().expect("bubblewrap")
}

/// What the kernel says of the session of the program with `mark` in its
/// arguments.
fn session_nice(mark: &str) -> String {
    let entries = std::fs::read_dir("/proc").expect("/proc").flatten();
    let dirs = entries.map(|entry| entry.path()).filter(|dir| {
        let read = |name| std::fs::read(dir.join(name)).unwrap_or_default();
        String::from_utf8_lossy(&read("cmdline")).contains(mark) && read("comm") == b"sh\n"
    });
    let said: Vec<String> = dirs
        .map(|dir| std::fs::read_to_string(dir.join("autogroup")).expect("autogroup"))
        .collect();
    said.first().expect("the program").clone()
}

/// Text that only one test's processes have in their arguments.
fn mark() -> String {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let next = NEXT.fetch_add(1, Ordering::Relaxed);
    format!("ruvi-mark-{}-{next}", std::process::id())
}

/// A sandbox with a process that ignores signals, and one that left the
/// session of its parent, once both run.
fn stubborn(service: &Service, mark: &str) -> Sandbox {
    let (mut out, stdout) = pipe().unwrap();
    let files = Files {
        stdout: Some(stdout.into()),
        ..Files::default()
    };
    let script = format!(
        "trap '' TERM HUP INT; setsid sh -c 'trap \"\" TERM HUP; sleep 1000; : {mark}' & \
         echo up; while :; do sleep 1000; done; : {mark}"
    );
    let sandbox = service.start(shell(&script), &files).unwrap();
    let mut up = [0; 3];
    out.read_exact(&mut up).unwrap();
    assert_eq!(&up, b"up\n");
    assert!(processes_with(mark) > 0);
    sandbox
}

#[test]
fn a_program_runs_with_its_pipes_and_tells_how_it_ended() {
    let Some(service) = Service::new() else {
        return;
    };
    let (stdin, mut input) = pipe().unwrap();
    let (mut output, stdout) = pipe().unwrap();
    let files = Files {
        stdin: Some(stdin.into()),
        stdout: Some(stdout.into()),
        stderr: None,
    };
    let request = shell("read line; echo \"got $line\"; echo lost >&2; exit 7");
    let mut sandbox = service.start(request, &files).unwrap();
    drop(files);
    assert_eq!(sandbox.try_wait().unwrap(), None);
    input.write_all(b"hello\n").unwrap();
    let mut text = String::new();
    output.read_to_string(&mut text).unwrap();
    // Nothing else is said in the program's name.
    assert_eq!(text, "got hello\n");
    assert_eq!(sandbox.wait().unwrap(), 7);
    assert_eq!(sandbox.try_wait().unwrap(), Some(7));

    let ended = service.run(shell("echo out; echo err >&2; kill -9 $$"));
    assert_eq!((ended.code, ended.out.as_str()), (128 + 9, "out\n"));
    assert_eq!(ended.err, "err\n");
}

#[test]
fn killing_a_sandbox_ends_all_of_it_first() {
    let Some(service) = Service::new() else {
        return;
    };
    let mark = mark();
    let mut sandbox = stubborn(&service, &mark);
    sandbox.kill().unwrap();
    assert_eq!(sandbox.wait().unwrap(), 128 + 9);
    assert_eq!(processes_with(&mark), 0);
}

/// Such as when the machine runs out of memory.
#[test]
fn a_killed_bubblewrap_is_only_told_when_all_is_gone() {
    let Some(service) = Service::new() else {
        return;
    };
    for _ in 0..10 {
        let mark = mark();
        let mut sandbox = stubborn(&service, &mark);
        let outside = i32::try_from(bubblewrap_with(&mark)).unwrap();
        let outside = rustix::process::Pid::from_raw(outside).unwrap();
        rustix::process::kill_process(outside, rustix::process::Signal::KILL).unwrap();
        assert_eq!(sandbox.wait().unwrap(), 128 + 9);
        assert_eq!(processes_with(&mark), 0);
    }
}

#[test]
fn what_a_program_left_running_is_gone_when_it_ended() {
    let Some(service) = Service::new() else {
        return;
    };
    let mark = mark();
    let script = format!("setsid sh -c 'sleep 1000; : {mark}' >/dev/null 2>&1 & exit 3");
    assert_eq!(service.run(shell(&script)).code, 3);
    assert_eq!(processes_with(&mark), 0);
}

#[test]
fn a_service_that_goes_away_takes_its_sandboxes_along() {
    let Some(service) = Service::new() else {
        return;
    };
    let mark = mark();
    drop(stubborn(&service, &mark));
    let start = Instant::now();
    while processes_with(&mark) > 0 {
        assert!(start.elapsed() < PATIENCE, "still there");
        std::thread::sleep(POLL_INTERVAL);
    }
}

#[test]
fn closing_ends_every_sandbox_first_and_starts_no_more() {
    let Some(service) = Service::new() else {
        return;
    };
    let mark = mark();
    let mut running: Vec<_> = (0..3).map(|_| stubborn(&service, &mark)).collect();
    service.broker.close();
    assert_eq!(processes_with(&mark), 0);
    for sandbox in &mut running {
        assert_eq!(sandbox.wait().unwrap(), 128 + 9);
    }
    let reason = service.refusal(shell("true"), &Files::default());
    assert!(reason.contains("ending this service"), "{reason}");
}

#[test]
fn a_service_has_a_limited_number_of_sandboxes() {
    let Some(service) = Service::new() else {
        return;
    };
    let start = || service.start(shell("sleep 1000"), &Files::default());
    let mut running: Vec<_> = (0..MAX_SANDBOXES).map(|_| start().unwrap()).collect();
    let reason = service.refusal(shell("true"), &Files::default());
    assert!(reason.contains("at once"), "{reason}");
    let mut last = running.pop().unwrap();
    last.kill().unwrap();
    // It may not even have started yet.
    let _ = last.wait();
    // The place is free a moment after the answer.
    let since = Instant::now();
    while start().is_err() {
        assert!(since.elapsed() < PATIENCE, "no place");
        std::thread::sleep(POLL_INTERVAL);
    }
}

#[test]
fn only_pipes_and_plain_files_are_passed_on() {
    let Some(service) = Service::new() else {
        return;
    };
    let (reads, writes) = pipe().unwrap();
    let (socket, _other) = std::os::unix::net::UnixStream::pair().unwrap();
    let path_only = {
        use std::os::unix::fs::OpenOptionsExt;
        let mut options = std::fs::OpenOptions::new();
        options.read(true).custom_flags(libc_o_path());
        options.open(service.at("project/file")).unwrap()
    };
    for (what, stdin) in [
        ("a folder", open(&service.at("project"))),
        ("a device", open(&PathBuf::from("/dev/null"))),
        ("a socket", socket.into()),
        ("a bare path", path_only.into()),
        ("the wrong end", writes.into()),
    ] {
        let files = Files {
            stdin: Some(stdin),
            ..Files::default()
        };
        let reason = service.refusal(shell("true"), &files);
        assert!(reason.contains("only pipes and plain files"), "{what}");
    }
    let files = Files {
        stdout: Some(reads.into()),
        ..Files::default()
    };
    let reason = service.refusal(shell("true"), &files);
    assert!(reason.contains("only pipes and plain files"), "{reason}");
    let files = Files {
        stdin: Some(open(&service.at("project/file"))),
        ..Files::default()
    };
    let mut sandbox = service.start(shell("grep -q project"), &files);
    assert_eq!(sandbox.as_mut().unwrap().wait().unwrap(), 0);
}

/// `O_PATH`, which the standard library has no name for.
fn libc_o_path() -> i32 {
    i32::try_from(rustix::fs::OFlags::PATH.bits()).unwrap()
}

#[test]
fn folders_are_as_the_request_says() {
    let Some(service) = Service::new() else {
        return;
    };
    let ask = |r: &mut SandboxRequest| {
        r.working_dir = service.at("data/work");
        r.write.push(service.at("data/work"));
        r.read.push(service.at("project"));
        r.mounts
            .push(service.mount("project", "/shown/project", false));
        r.mounts.push(Mount {
            source: None,
            dest: service.at("project/src"),
            write: false,
        });
        r.read.push("/shown/project".into());
        r.mounts.push(Mount {
            source: Some("/dev/null".into()),
            dest: service.at("project/.git/config"),
            write: false,
        });
        r.env.insert("NAME".into(), "a b=c".into());
    };
    std::fs::write(service.at("project/src/hidden"), "x").unwrap();
    let script = "echo made > new; cat /shown/project/file; echo; pwd; echo \"$NAME\"; \
        (echo x > /shown/project/file) 2>/dev/null || echo read-only; env | wc -l";
    let expected = format!(
        "project\n{}\na b=c\nread-only\n",
        service.at("data/work").display()
    );
    let out = service.sh(script, ask);
    assert!(out.starts_with(&expected), "{out}");
    let made = std::fs::read_to_string(service.at("data/work/new")).unwrap();
    assert_eq!(made, "made\n");
    let project = service.at("project");
    let script = format!(
        "cd {}; ls -A src; cat .git/config; echo end",
        project.display()
    );
    assert_eq!(service.sh(&script, ask), "end\n");
    // Mount points that were made for it belong to the sandbox alone.
    assert!(!service.at("shown").exists());
}

#[test]
fn limits_apply_and_never_raise() {
    let Some(service) = Service::new() else {
        return;
    };
    let limits = |limits: Limits| {
        service.sh("ulimit -t; ulimit -f; ulimit -n; ulimit -v", |r| {
            r.limits = limits;
        })
    };
    let own = limits(Limits::default());
    let set = limits(Limits {
        cpu_seconds: Some(9),
        file_bytes: Some(512 * 2048),
        open_files: Some(50),
        address_space_bytes: Some(1 << 30),
        ..Limits::default()
    });
    assert_eq!(set, "9\n2048\n50\n1048576\n");
    let raised = limits(Limits {
        open_files: Some(u64::MAX - 1),
        ..Limits::default()
    });
    assert_eq!(raised, own);
}

/// The program can't read or change it, so the test looks from outside.
#[test]
fn a_sandbox_steps_back_as_asked() {
    let Some(service) = Service::new() else {
        return;
    };
    for (nice, seen) in [(None, 0), (Some(7), 7), (Some(u8::MAX), 19)] {
        let (mut out, stdout) = pipe().unwrap();
        let files = Files {
            stdout: Some(stdout.into()),
            ..Files::default()
        };
        let mark = mark();
        let mut request = shell(&format!("nice; sleep 1000; : {mark}"));
        request.limits.nice = nice;
        let sandbox = service.start(request, &files).unwrap();
        let mut said = vec![0; format!("{seen}\n").len()];
        out.read_exact(&mut said).unwrap();
        assert_eq!(String::from_utf8(said).unwrap(), format!("{seen}\n"));
        // A kernel without it has no such file.
        if std::path::Path::new("/proc/self/autogroup").exists() {
            let session = session_nice(&mark);
            assert!(session.ends_with(&format!(" nice {seen}\n")), "{session}");
        }
        sandbox.kill().unwrap();
    }
}

/// The last look before the program starts, should a mount have gone wrong.
#[test]
fn nothing_runs_when_a_protected_folder_can_be_written() {
    use std::os::unix::fs::MetadataExt;
    if Service::new().is_none() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().canonicalize().unwrap();
    let meta = folder.metadata().unwrap();
    let id = format!("{}:{}", meta.dev(), meta.ino());
    let path = folder.to_str().unwrap();
    let run = |args: &[&str]| {
        let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_ruvi"));
        command.args(["--sandbox-exec", "--place", path, &id, "--child"]);
        command.args(args).stderr(std::process::Stdio::piped());
        // What Ruvi hands over: the program's files, and a pipe for the report.
        let (ours, theirs) = std::os::unix::net::UnixStream::pair().unwrap();
        let null = std::fs::File::open("/dev/null").unwrap();
        send_line(&ours, &"files", &[null.as_fd(); 3]).unwrap();
        command.stdin(std::os::fd::OwnedFd::from(theirs));
        // Or it could get what another test gives its sandbox.
        let child = ruvi_protocols::service_sandbox::spawn_with_files(&mut command, &[]);
        let out = child.unwrap().wait_with_output().unwrap();
        String::from_utf8(out.stderr).unwrap()
    };
    let said = run(&["--read-only", path, "--", "/bin/true"]);
    assert!(said.contains("is not read-only"), "{said}");
    let said = run(&["--read-only", "/none", "--", "/bin/true"]);
    assert!(said.contains("no longer the same"), "{said}");
}
