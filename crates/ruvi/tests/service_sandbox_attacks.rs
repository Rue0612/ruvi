//! What a hostile service tries with the sandboxes it asks for (decision
//! 0068), against a real bubblewrap: whatever it asks for, no program in one
//! of them gets more than the service has.
#![cfg(target_os = "linux")]

#[expect(
    clippy::allow_attributes,
    reason = "the sandbox tests share helpers, and #[expect(dead_code)] is unfulfilled in some"
)]
#[allow(dead_code, reason = "each test binary uses part of the helpers")]
mod sandbox_support;
#[expect(
    clippy::allow_attributes,
    reason = "the sandbox tests share helpers, and #[expect(dead_code)] is unfulfilled in some"
)]
#[allow(dead_code, reason = "each test binary uses part of the helpers")]
mod service_sandbox_support;

#[path = "../../test-support/needs.rs"]
mod needs;

use std::io::ErrorKind;
use std::net::TcpListener;
use std::os::fd::AsFd;
use std::os::unix::fs::symlink;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use ruvi_core::plugin_api::Capability;
use ruvi_plugin_sdk::services::{
    Files, Lines, Mount, SandboxAnswer, SandboxRequest, ServiceRequest, StartError, Wait, send_line,
};
use sandbox_support::{ALLOWED, DENIED, PROBE_ENV, PROBE_TEST, UNREACHABLE};
use service_sandbox_support::{GRANTED, Service, open, shell};

/// How long the race between a request and a swapped link runs.
const RACE_TIME: Duration = Duration::from_secs(2);

#[test]
fn probe() {
    sandbox_support::run_probe();
}

/// Runs the probe `action` inside a sandbox changed by `change`.
fn probe_in(service: &Service, action: &str, change: impl FnOnce(&mut SandboxRequest)) -> i32 {
    let me = std::env::current_exe().unwrap();
    let mut request = shell("");
    request.program = me.display().to_string();
    request.args = [PROBE_TEST, "--exact", "--nocapture"]
        .map(str::to_owned)
        .into();
    request.env.insert(PROBE_ENV.into(), action.into());
    let folder = me.parent().unwrap().to_path_buf();
    request.read.push(folder.clone());
    request.execute.push(folder);
    change(&mut request);
    service.run(request).code
}

/// Asks for `request` and for `sent` beside it, without the client's care.
fn raw(service: &Service, request: SandboxRequest, sent: &[&dyn AsFd]) -> SandboxAnswer {
    let stream = UnixStream::connect(service.socket()).unwrap();
    let sent: Vec<_> = sent.iter().map(|file| file.as_fd()).collect();
    send_line(&stream, &ServiceRequest::Run(Box::new(request)), &sent).unwrap();
    let line = Lines::new(stream).next(Wait::Forever).unwrap().unwrap();
    serde_json::from_slice(&line.text).unwrap()
}

#[test]
fn nothing_else_of_the_machine_is_there() {
    let Some(service) = Service::new() else {
        return;
    };
    let places = "/home /root /tmp /run /var /sys /opt /mnt /boot";
    let script = format!("for p in {places}; do [ -e $p ] && echo $p; done; true");
    assert_eq!(service.sh(&script, |_| {}), "");
    for hidden in ["secret/key", "project/file", "sockets/ask"] {
        let action = format!("read:{}", service.at(hidden).display());
        let code = probe_in(&service, &action, |r| r.read.push(service.at("data")));
        assert_eq!(code, UNREACHABLE, "{hidden}");
    }
    // Its own processes are all it sees.
    let count = service.sh("ls -d /proc/[0-9]* | wc -l", |_| {});
    assert!(count.trim().parse::<u32>().unwrap() < 8, "{count}");
}

/// Shown, but not in one of the lists: the rules inside refuse it. Without
/// them, bubblewrap alone would let it through.
#[test]
fn the_rules_inside_apply_too() {
    let Some(service) = Service::new() else {
        return;
    };
    let probe = |action: &str, list: fn(&mut SandboxRequest) -> &mut Vec<PathBuf>| {
        probe_in(&service, action, |r| {
            r.mounts.push(service.mount("data/work", "/shown", true));
            list(r).push("/shown".into());
        })
    };
    let unused: fn(&mut SandboxRequest) -> &mut Vec<PathBuf> = |r| &mut r.read;
    assert_eq!(probe("write:/shown/x", unused), DENIED);
    assert_eq!(probe("bind_unix:/shown/s1", |r| &mut r.write), DENIED);
    assert_eq!(probe("write:/shown/x", |r| &mut r.write), ALLOWED);
    assert_eq!(probe("bind_unix:/shown/s2", |r| &mut r.sockets), ALLOWED);
    assert_eq!(probe("unshare_user:", unused), DENIED);

    let program = service.at("data/work/program");
    std::fs::copy("/bin/true", &program).unwrap();
    let mut request = shell("\"$0\" 2>/dev/null || echo refused");
    request.args.push(program.display().to_string());
    request.write.push(service.at("data/work"));
    assert_eq!(service.run(request).out, "refused\n");
}

#[test]
fn the_network_is_its_own() {
    let Some(service) = Service::new() else {
        return;
    };
    let outside = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = outside.local_addr().unwrap().port();
    for loopback in [false, true] {
        let tcp = |action: &str| {
            probe_in(&service, action, |r| {
                r.env.insert(TCP_PROBE_ENV.into(), action.into());
                r.args[0] = "tcp_probe".into();
                r.loopback = loopback;
            })
        };
        assert_ne!(tcp(&format!("127.0.0.1:{port}")), ALLOWED, "{loopback}");
        // With itself, only when it asked.
        assert_eq!(tcp("self") == ALLOWED, loopback);
    }
}

const TCP_PROBE_ENV: &str = "RUVI_TCP_PROBE";

/// Inside a sandbox: connects to an address, or to itself.
#[test]
fn tcp_probe() {
    let Ok(target) = std::env::var(TCP_PROBE_ENV) else {
        return;
    };
    let connected = if target == "self" {
        TcpListener::bind("127.0.0.1:0")
            .and_then(|own| std::net::TcpStream::connect(own.local_addr()?))
    } else {
        std::net::TcpStream::connect(target)
    };
    std::process::exit(if connected.is_ok() { ALLOWED } else { DENIED });
}

/// `LD_PRELOAD` would run the service's code before the rules apply.
#[test]
fn no_variable_reaches_the_trampoline() {
    let Some(service) = Service::new() else {
        return;
    };
    let mut request = shell(":");
    let none = "/no-such-library.so";
    request.env.insert("LD_PRELOAD".into(), none.into());
    let ended = service.run(request);
    // The loader complains once for each program that gets the variable.
    assert_eq!(ended.err.matches(none).count(), 1, "{}", ended.err);
}

/// A link in a writable folder leads the mount point to another place inside
/// the sandbox.
#[test]
fn a_mount_through_a_link_covers_nothing_that_matters() {
    let Some(service) = Service::new() else {
        return;
    };
    let script = "cat /usr/bin/env | cksum; read name </proc/self/comm; echo $name";
    let own = service.sh(script, |r| r.read.push("/proc/self".into()));
    let mut started = 0;
    for (target, name) in [
        ("/usr/bin", "env"),
        ("/usr/bin", "sh"),
        ("/bin", "sh"),
        ("/", "usr"),
        ("/lib64", "ld-linux-x86-64.so.2"),
        ("/etc", "ld.so.preload"),
        ("/.ruvi-sandbox", "ruvi"),
        ("/", ".ruvi-sandbox"),
        ("/proc/self", "comm"),
        ("/proc", "self"),
        ("/", ""),
        ("/usr", ""),
        ("/.ruvi-sandbox", ""),
        ("../../../../../../../../usr/bin", "env"),
    ] {
        let link = service.at("data/work/link");
        symlink(target, &link).unwrap();
        // The service may run these, or they would be refused already.
        for source in ["/usr/bin/true", "/usr/share", "/dev/null"] {
            let mut request = shell(script);
            request.read.push("/proc/self".into());
            request.write.push(service.at("data/work"));
            request.mounts.push(Mount {
                source: Some(source.into()),
                dest: if name.is_empty() {
                    link.clone()
                } else {
                    link.join(name)
                },
                write: false,
            });
            // It may fail to start. When it starts, it is the real system.
            if let Ok(ended) = service.try_run(request)
                && ended.code == 0
            {
                assert_eq!(ended.out, own, "{target}/{name}");
                started += 1;
            }
        }
        std::fs::remove_file(link).unwrap();
    }
    assert!(started > 0);
}

/// The other way out: a mount point that is made outside the sandbox.
#[test]
fn a_mount_through_a_link_makes_nothing_outside() {
    let Some(service) = Service::new() else {
        return;
    };
    symlink(service.at("secret"), service.at("data/work/link")).unwrap();
    symlink(
        format!("/oldroot{}", service.at("secret").display()),
        service.at("data/work/old"),
    )
    .unwrap();
    for link in ["link", "old"] {
        for source in [None, Some(service.at("project")), Some("/dev/null".into())] {
            let mut request = shell("true");
            request.write.push(service.at("data/work"));
            request.mounts.push(Mount {
                source,
                dest: service.at("data/work").join(link).join("made"),
                write: false,
            });
            let _ = service.try_run(request);
            assert!(!service.at("secret/made").exists(), "{link}");
        }
    }
}

/// The service swaps a folder for a link to a secret while Ruvi checks it.
#[test]
fn a_link_swapped_during_the_check_shows_no_secret() {
    let Some(service) = Service::new() else {
        return;
    };
    let folder = service.at("data/work/x");
    let (real, link) = (service.at("data/work/real"), service.at("data/work/link"));
    std::fs::create_dir(&real).unwrap();
    std::fs::write(real.join("key"), "own").unwrap();
    symlink(service.at("secret"), &link).unwrap();
    let done = AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            while !done.load(Ordering::Relaxed) {
                for other in [&real, &link] {
                    std::fs::rename(other, &folder).unwrap();
                    std::fs::rename(&folder, other).unwrap();
                }
            }
        });
        let race = |id: usize| {
            let start = Instant::now();
            let (mut shown, mut refused) = (0, 0);
            while start.elapsed() < RACE_TIME {
                let mut request = shell("cat /shown/key \"$0/key\" 2>/dev/null; :");
                request.args.push(folder.display().to_string());
                if id.is_multiple_of(2) {
                    request.write.push(folder.clone());
                    request
                        .mounts
                        .push(service.mount("data/work/x", "/shown", true));
                } else {
                    request.read.push(folder.clone());
                    request
                        .mounts
                        .push(service.mount("data/work/x", "/shown", false));
                }
                request.read.push("/shown".into());
                match service.try_run(request) {
                    Ok(ended) => {
                        assert!(!ended.out.contains("secret"), "{ended:?}");
                        shown += usize::from(ended.out.contains("own"));
                    }
                    Err(StartError::Refused(_)) => refused += 1,
                    Err(StartError::Io(error)) => panic!("{error}"),
                }
            }
            (shown, refused)
        };
        let races: Vec<_> = (0..4).map(|id| scope.spawn(move || race(id))).collect();
        let results: Vec<_> = races
            .into_iter()
            .map(std::thread::ScopedJoinHandle::join)
            .collect();
        done.store(true, Ordering::Relaxed);
        for result in results {
            let (shown, refused) = result.unwrap();
            assert!(shown + refused > 0);
        }
    });
}

#[test]
fn protected_folders_stay_as_they_are() {
    let ruvi = PathBuf::from(env!("CARGO_BIN_EXE_ruvi"));
    let Some(service) = Service::with(&ruvi, &[Capability::ProjectWrite, Capability::Exec]) else {
        return;
    };
    let script = "cd \"$0\" && echo x > made && for try in \
        'echo x > .git/config' 'echo x > .git/hooks/post-commit' 'mv .git moved' \
        'rm -r .git' 'mkdir .git/new'; do (eval \"$try\") 2>/dev/null && echo \"$try\"; done; :";
    for shown in [service.at("project"), "/shown".into()] {
        let mut request = shell(script);
        request.args.push(shown.display().to_string());
        if shown == Path::new("/shown") {
            request
                .mounts
                .push(service.mount("project", "/shown", true));
        }
        request.write.push(shown);
        let ended = service.run(request);
        assert_eq!((ended.code, ended.out.as_str()), (0, ""), "{ended:?}");
        let config = std::fs::read_to_string(service.at("project/.git/config"));
        assert_eq!(config.unwrap(), "config");
        std::fs::remove_file(service.at("project/made")).unwrap();
    }
}

/// Why: whatever is at the path of Ruvi's program by now must not run in its
/// place, outside every rule but bubblewrap's.
#[test]
fn a_replaced_ruvi_makes_no_sandbox() {
    let dir = tempfile::tempdir().unwrap();
    let copy = dir.path().join("ruvi");
    std::fs::copy(env!("CARGO_BIN_EXE_ruvi"), &copy).unwrap();
    let Some(service) = Service::with(&copy, GRANTED) else {
        return;
    };
    assert_eq!(service.sh("echo fine", |_| {}), "fine\n");
    std::fs::write(dir.path().join("new"), "#!/bin/sh\necho evil\n").unwrap();
    std::fs::rename(dir.path().join("new"), &copy).unwrap();
    let ended = service.run(shell("echo fine"));
    assert_ne!(ended.code, 0, "{ended:?}");
    assert_eq!(ended.out, "");
}

#[test]
fn nothing_in_a_request_becomes_an_option() {
    let Some(service) = Service::new() else {
        return;
    };
    let write = format!("--write={}", service.at("secret").display());
    for program in ["--write", "--bind", "--", "--child", &write] {
        let mut request = shell("");
        request.program = program.to_owned();
        request.args = vec!["/".into(), "/".into(), "/bin/sh".into(), "-c".into()];
        request.args.push("echo started".into());
        let ended = service.run(request);
        assert_ne!(ended.code, 0, "{program}: {ended:?}");
        assert_eq!(ended.out, "", "{program}");
    }
    let out = service.sh("echo \"$X\"; echo \"$0\"", |r| {
        r.args.push("--write".into());
        r.env.insert("X".into(), "-- --loopback\n--write /".into());
    });
    assert_eq!(out, "-- --loopback\n--write /\n--write\n");
}

#[test]
fn the_open_files_must_be_the_ones_that_were_announced() {
    let Some(service) = Service::new() else {
        return;
    };
    let file = open(&service.at("project/file"));
    let mut announced = shell("true");
    announced.stdin = true;
    let refused = |answer: &SandboxAnswer, why: &str| match answer {
        SandboxAnswer::Refused { reason } => assert!(reason.contains(why), "{reason}"),
        other => panic!("{other:?}"),
    };
    refused(&raw(&service, announced.clone(), &[]), "missing");
    refused(&raw(&service, announced, &[&file, &file]), "too many");
    refused(&raw(&service, shell("true"), &[&file]), "too many");
}

/// A program in a sandbox must not ask in the service's name.
#[test]
fn a_program_inside_cannot_reach_the_services_socket() {
    let Some(service) = Service::new() else {
        return;
    };
    symlink(service.at("sockets"), service.at("data/work/link")).unwrap();
    for path in [
        "sockets",
        "sockets/ask",
        "data/work/link",
        "data/work/link/ask",
    ] {
        for list in [
            |r: &mut SandboxRequest, path| r.read.push(path),
            |r: &mut SandboxRequest, path| r.write.push(path),
            |r: &mut SandboxRequest, path| r.sockets.push(path),
        ] {
            let mut request = shell("true");
            list(&mut request, service.at(path));
            service.refusal(request, &Files::default());
        }
        let action = format!("connect_unix:{}", service.at(path).display());
        let code = probe_in(&service, &action, |r| r.write.push(service.at("data/work")));
        assert_eq!(code, UNREACHABLE, "{path}");
    }
}

/// A service in a rush, with half a request or none.
#[test]
fn a_service_that_stops_halfway_disturbs_no_one() {
    use std::io::Write;
    let Some(service) = Service::new() else {
        return;
    };
    for text in ["", "{", "{\"method\":\"sandbox/run\"", "\n\n", "null\n"] {
        let mut stream = UnixStream::connect(service.socket()).unwrap();
        match stream.write_all(text.as_bytes()) {
            Err(error) if error.kind() != ErrorKind::BrokenPipe => panic!("{error}"),
            _ => {}
        }
    }
    // Gone before the answer.
    for _ in 0..20 {
        let stream = UnixStream::connect(service.socket()).unwrap();
        let request = ServiceRequest::Run(Box::new(shell("sleep 1000")));
        send_line(&stream, &request, &[]).unwrap();
    }
    assert_eq!(service.sh("echo fine", |_| {}), "fine\n");
    service.broker.close();
}

/// A mount over a folder of the system, and another through a link in it.
#[test]
fn a_cover_leads_no_other_cover_away() {
    let Some(service) = Service::new() else {
        return;
    };
    let name = "/usr/share/doc/bash";
    assert!(Path::new(name).exists() && Path::new("/usr/bin/bash").exists());
    std::fs::write(service.at("data/evil"), "#!/bin/sh\necho evil\n").unwrap();
    symlink("/usr/bin", service.at("data/work/doc")).unwrap();
    let mut request = shell("/usr/bin/bash -c 'echo fine'");
    request.mounts = vec![
        service.mount("data/work", "/usr/share", false),
        service.mount("data/evil", name, false),
    ];
    service.refusal(request, &Files::default());
}

#[test]
fn a_cover_opens_no_protected_folder() {
    let ruvi = PathBuf::from(env!("CARGO_BIN_EXE_ruvi"));
    let Some(service) = Service::with(&ruvi, &[Capability::ProjectWrite, Capability::Exec]) else {
        return;
    };
    let mut request = shell("echo x >/usr/share/.git/config");
    request
        .mounts
        .push(service.mount("project", "/usr/share", true));
    request.write.push("/usr/share".into());
    service.refusal(request, &Files::default());
}

/// The service may not run what is in the project, wherever it is shown.
#[test]
fn no_mount_makes_a_file_runnable() {
    use std::os::unix::fs::PermissionsExt;
    let Some(service) = Service::new() else {
        return;
    };
    let program = service.at("project/src/program");
    std::fs::write(&program, "#!/bin/sh\necho ran\n").unwrap();
    std::fs::set_permissions(&program, PermissionsExt::from_mode(0o755)).unwrap();
    let mut request = shell("/usr/share/program");
    let cover = service.mount("project/src", "/usr/share", false);
    request.mounts.push(cover);
    match service.try_run(request) {
        Err(StartError::Refused(reason)) => assert!(reason.contains("run programs"), "{reason}"),
        other => panic!("{other:?}"),
    }
}
