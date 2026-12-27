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
