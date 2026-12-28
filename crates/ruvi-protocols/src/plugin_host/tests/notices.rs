//! What the user is told about a plugin when it starts.

use super::*;

// Why: a command's error replaces the message on the screen, so what the
// user has to do must come after it.
#[test]
fn missing_permissions_are_reported_once() {
    let (mut host, _) = host();
    let mut d = def("a", "echo", &[]);
    d.missing = vec![Capability::Ui, Capability::Exec];
    host.register(d);
    host.run_command("a", cmd("One"));
    let mut seen = Vec::new();
    assert!(wait_for(&mut host, &mut seen, finished("a")));
    host.run_command("a", cmd("Two"));
    assert!(wait_for(&mut host, &mut seen, |e| matches!(
        e,
        HostEvent::CommandFinished { command, .. } if command == "Two"
    )));
    let notices: Vec<&String> = seen
        .iter()
        .filter_map(|e| match e {
            HostEvent::Notice { message, .. } => Some(message),
            _ => None,
        })
        .collect();
    assert_eq!(notices.len(), 1, "{notices:?}");
    let first = seen.iter().position(finished("a"));
    let told = seen
        .iter()
        .position(|e| matches!(e, HostEvent::Notice { .. }));
    assert!(first < told, "{seen:?}");
    assert!(notices[0].contains("\"ui\", \"exec\""));
    assert!(notices[0].contains("[plugin.a]"), "{}", notices[0]);
    assert!(!notices[0].contains("[plugin.<name>]"), "{}", notices[0]);
    host.shutdown();
}

#[test]
fn runtime_site_denial_emits_single_rate_limited_notice() {
    use std::io::{Read, Write};
    use std::os::unix::net::UnixStream;
    use std::sync::mpsc;

    use super::site_denial::DenialLimiter;
    use super::site_gate::SiteGate;
    use super::supervisor::Out;
    use crate::site_filter::LiveSites;

    if !needs::available(&[Need::UnixSocket]) {
        return;
    }
    let (tx, rx) = mpsc::channel();
    let out = Out::for_test(tx);
    let limiter = DenialLimiter::default();
    let on_denied = limiter.callback("demo".to_owned(), out);
    let launch = Launch {
        name: "demo".to_owned(),
        sites: Some(LiveSites::new(
            ["api.example.com".parse().unwrap()].into(),
            None,
        )),
        sandbox: Some(SandboxLauncher {
            bubblewrap: Some(std::path::PathBuf::from("/usr/bin/bwrap")),
            ..SandboxLauncher::default()
        }),
        ..Launch::default()
    };
    let gate = SiteGate::open(&launch, Some(on_denied)).unwrap().unwrap();
    for _ in 0..3 {
        let mut stream = UnixStream::connect(gate.socket()).unwrap();
        stream
            .write_all(b"CONNECT evil.example.com:443 HTTP/1.1\r\n\r\n")
            .unwrap();
        let mut reply = String::new();
        stream.read_to_string(&mut reply).unwrap();
        assert!(reply.starts_with("HTTP/1.1 403 Forbidden\r\n"), "{reply}");
    }
    let first = rx.recv_timeout(Duration::from_secs(2)).unwrap();
    match first {
        HostEvent::Notice { plugin, message } => {
            assert_eq!(plugin, "demo");
            assert!(message.contains("demo"), "{message}");
            assert!(message.contains("evil.example.com"), "{message}");
            assert!(message.contains("[plugin.demo]"), "{message}");
        }
        other => panic!("expected notice, got {other:?}"),
    }
    assert!(
        rx.try_recv().is_err(),
        "repeated denials within cooldown must be deduplicated"
    );
}
